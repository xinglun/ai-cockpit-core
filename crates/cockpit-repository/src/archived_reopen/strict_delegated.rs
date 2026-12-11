use super::*;
use cockpit_protocol::{
    ArchivedRecoveryOperation, ArchivedRecoveryRequest, TaskAuthorizationCaller,
    TaskAuthorizationTarget, canonical_json, digest_json,
};
use serde_json::{Value, json};

mod readback;
#[path = "strict_delegated/witness_rule.rs"]
mod witness_rule;

use witness_rule::exact_delegated_reopen_witness;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegatedReopenTargetKind {
    DelegatedReopenTarget,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelegatedReopenTargetIntent {
    pub schema_version: u32,
    pub kind: DelegatedReopenTargetKind,
    pub work_item_id: String,
    pub repository_id: String,
    pub archive_head: String,
    pub delegated_actor: String,
    pub target: TaskAuthorizationTarget,
    pub provider_origin: String,
    pub provider_repository_id: String,
    pub ci_selector: String,
    pub release_tag: String,
    pub delegation_digest: Digest,
}

#[derive(Debug)]
pub struct DelegatedReopenPlan {
    decision_bytes: Vec<u8>,
    approval_plan: Value,
}

impl DelegatedReopenPlan {
    pub fn decision_bytes(&self) -> &[u8] {
        &self.decision_bytes
    }

    pub fn approval_plan(&self) -> &Value {
        &self.approval_plan
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedReopenDestination {
    pub target: TaskAuthorizationTarget,
    pub provider_origin: String,
    pub provider_repository_id: String,
    pub ci_selector: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegatedReopenRunState {
    Running,
    Passed,
    Failed,
    TimedOut,
    Cancelled,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedReopenRun {
    pub provider_repository_id: String,
    pub selector: String,
    pub run_id: String,
    pub sequence: u64,
    pub attempt: u32,
    pub head: String,
    pub state: DelegatedReopenRunState,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedReopenAttempt {
    pub run_id: String,
    pub sequence: u64,
    pub attempt: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelegatedReopenObservation {
    pub destination: DelegatedReopenDestination,
    pub archive_head: String,
    pub release_tag: String,
    pub base_commit: String,
    pub same_project_default_tip: Option<String>,
    pub tag_commit: Option<String>,
    pub release_absent: bool,
    pub complete_ci: bool,
    pub authoritative_attempt: DelegatedReopenAttempt,
    pub runs: Vec<DelegatedReopenRun>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CiEvidence {
    provider: String,
    provider_origin: String,
    provider_repository_id: String,
    selector: String,
    head: String,
    run_id: String,
    sequence: u64,
    attempt: u32,
}

pub(crate) fn has_structured_ci_evidence(
    root: &Path,
    decision: &Value,
) -> Result<bool, ObserverError> {
    let delegation = &decision["delegation"];
    if delegation.get("ciEvidence").is_none() {
        return Ok(false);
    }
    let raw = delegation["ciEvidence"].clone();
    let evidence: CiEvidence = serde_json::from_value(raw).map_err(|error| {
        refuse(
            root,
            format!("invalid strict delegated CI evidence: {error}"),
        )
    })?;
    if decision["failureEvidenceRefs"] != json!([])
        || !provider_origin(&evidence.provider_origin)
        || !git_commit(&evidence.head)
        || ![
            evidence.provider,
            evidence.provider_repository_id,
            evidence.selector,
            evidence.run_id,
        ]
        .iter()
        .all(|item| safe_identifier(item))
        || evidence.sequence == 0
        || evidence.attempt == 0
    {
        return Err(refuse(root, "invalid exact structured CI evidence"));
    }
    Ok(true)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DelegatedObservationUnavailable {
    CapabilityUnavailable,
    AuthorizationUnavailable,
    ConnectivityUnknown,
    ResponseUnknown,
}

pub trait DelegatedReopenObservationPort {
    fn configured_destination(&self) -> &DelegatedReopenDestination;

    fn identify_destination(
        &self,
    ) -> Result<DelegatedReopenDestination, DelegatedObservationUnavailable>;

    fn observe(
        &self,
        subject: &DelegatedReopenTargetIntent,
    ) -> Result<DelegatedReopenObservation, DelegatedObservationUnavailable>;
}

impl DelegatedReopenTargetIntent {
    fn destination(&self) -> DelegatedReopenDestination {
        DelegatedReopenDestination {
            target: self.target.clone(),
            provider_origin: self.provider_origin.clone(),
            provider_repository_id: self.provider_repository_id.clone(),
            ci_selector: self.ci_selector.clone(),
        }
    }
}

pub fn prepare_delegated_archived_reopen(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
) -> Result<DelegatedReopenPlan, ObserverError> {
    prepare_delegated_archived_reopen_with_observer(root, wi, target, runtime, caller, None)
}

pub fn resume_delegated_archived_reopen(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    decision_bytes: &[u8],
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
) -> Result<Value, ObserverError> {
    resume_delegated_archived_reopen_with_observer(
        root,
        wi,
        target,
        decision_bytes,
        runtime,
        caller,
        None,
    )
}

fn exact_request(input: Value) -> ArchivedRecoveryRequest {
    ArchivedRecoveryRequest {
        operation: ArchivedRecoveryOperation::Reopen,
        input,
    }
}

fn value(root: &Path, input: impl Serialize) -> Result<Value, ObserverError> {
    serde_json::to_value(input).map_err(|error| refuse(root, error.to_string()))
}

pub(crate) fn decode_target_intent(
    root: &Path,
    wi: &str,
    input: &Value,
) -> Result<Option<DelegatedReopenTargetIntent>, ObserverError> {
    if input["kind"] != "delegated_reopen_target" {
        return Ok(None);
    }
    let target: DelegatedReopenTargetIntent =
        serde_json::from_value(input.clone()).map_err(|error| refuse(root, error.to_string()))?;
    let name = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && !part.starts_with(['-', '.'])
            && !part.ends_with(".lock")
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            && !part.contains("..")
    };
    if target.schema_version != 1
        || target.work_item_id != wi
        || target.repository_id != repository_id(root).to_string()
        || !git_commit(&target.archive_head)
        || !text(&target.delegated_actor)
        || !name(&target.target.provider)
        || !provider_origin(&target.provider_origin)
        || !safe_identifier(&target.provider_repository_id)
        || !safe_identifier(&target.ci_selector)
        || target.target.repository.len() > 400
        || !target.target.repository.split('/').all(name)
        || target.target.base_branch.len() > 240
        || !target.target.base_branch.split('/').all(name)
        || target.release_tag.len() > 64
        || !name(&target.release_tag)
    {
        return Err(refuse(root, "invalid exact delegated reopen target intent"));
    }
    Ok(Some(target))
}

pub(crate) fn validate_target_contract(
    root: &Path,
    contract: &Contract,
    intent: &DelegatedReopenTargetIntent,
) -> Result<(), ObserverError> {
    let policy = contract
        .task_authorization_policy()
        .map_err(|error| refuse(root, error))?
        .ok_or_else(|| {
            refuse(
                root,
                "delegated reopen needs a current owner-reviewed task policy",
            )
        })?;
    if policy.agent_actor != intent.delegated_actor
        || !policy
            .allowed_actions
            .iter()
            .any(|action| action == cockpit_protocol::REOPEN_ARCHIVED_WORK_ITEM_ACTION)
        || policy
            .public_target
            .as_ref()
            .is_some_and(|target| *target != intent.target)
    {
        return Err(refuse(
            root,
            "delegated reopen target exceeds the owner-reviewed task policy",
        ));
    }
    Ok(())
}

fn safe_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:/-".contains(&byte))
}

fn provider_origin(origin: &str) -> bool {
    let Some(authority) = origin.strip_prefix("https://") else {
        return false;
    };
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
        && port.is_none_or(|port| {
            port.parse::<u16>()
                .is_ok_and(|number| number != 0 && port == number.to_string())
        })
}

fn git_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && text.bytes().any(|byte| byte != b'0')
}

struct TargetWitness {
    delegation: ReopenDelegation,
    delegation_path: String,
    manifest_digest: Digest,
    finish: String,
    local_tag: github_observation::LocalTag,
    approval: Digest,
    owner: task_authorization::ArchivedReopenOwner,
    physical_checkout: Digest,
}

fn local_witness(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
) -> Result<TargetWitness, ObserverError> {
    let request = exact_request(value(root, target)?);
    decode_target_intent(root, wi, &request.input)?;
    let git = cockpit_git::GitRepository::discover(root)
        .map_err(|error| refuse(root, error.to_string()))?;
    if !git.matches_worktree_root(root)
        || git
            .committed_head_bounded()
            .map_err(|error| refuse(root, error.to_string()))?
            != target.archive_head
    {
        return Err(refuse(
            root,
            "delegated reopen archive HEAD changed or is outside this repository",
        ));
    }
    let relative = format!(".ai/work-items/archive/{wi}.archive.json");
    if legacy_closeout_source::committed_record_matches(&git, &target.archive_head, &relative, true)
        != Some(true)
    {
        return Err(refuse(
            root,
            "delegated reopen requires the exact committed archive manifest",
        ));
    }
    let manifest = read_json(&root.join(&relative))?;
    verify_archive_manifest(root, wi, &manifest)?;
    if manifest["state"] != "archived"
        || manifest.get("retirementDisposition").is_some()
        || manifest.get("supersededBy").is_some()
    {
        return Err(refuse(
            root,
            "delegated reopen needs a current nonterminal archive",
        ));
    }
    for (dir, suffixes) in [
        (
            ".ai/decisions",
            ["close.json", "retirement.json", "finalize.json"].as_slice(),
        ),
        (
            ".ai/work-items/active",
            ["contract.json", "summary.json"].as_slice(),
        ),
    ] {
        for suffix in suffixes {
            let path = root.join(dir).join(format!("{wi}.{suffix}"));
            match fs::symlink_metadata(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => return Err(ObserverError::Read { path, source }),
                Ok(_) => {
                    return Err(refuse(
                        path,
                        "delegated reopen subject is terminal or already active",
                    ));
                }
            }
        }
    }
    if load_recovery_decision(root, wi, None)?
        .is_some_and(|decision| matches!(decision.decision.as_str(), "successor" | "supersede"))
    {
        return Err(refuse(
            root,
            "delegated reopen subject already has an authorized successor",
        ));
    }
    let approval =
        task_authorization::require_strict_archived_recovery(root, wi, &request, runtime, caller)?;
    let owner =
        task_authorization::require_delegated_reopen_owner(root, wi, &request, runtime, caller)?;
    let (delegation, path, digest) = current_delegation(root, wi, runtime)?;
    validate_delegation(root, wi, &delegation, runtime, true)?;
    if delegation.actor != owner.actor
        || digest != target.delegation_digest.to_string()
        || delegation.release_tag != target.release_tag
        || !delegation
            .triggers
            .iter()
            .any(|trigger| trigger == "hosted_ci_failure")
    {
        return Err(refuse(
            root,
            "current standing delegation does not match the approved reopen target",
        ));
    }
    if readback::used(root, wi, &digest)? >= delegation.max_reopens as usize {
        return Err(refuse(
            root,
            "the exact standing delegation has no reopen quota remaining",
        ));
    }
    let finish = finish_commit(root, wi)?;
    let local_tag = github_observation::local_tag(root, &target.release_tag)?;
    if let github_observation::LocalTag::Commit { commit, .. } = &local_tag
        && *commit != finish
    {
        return Err(refuse(
            root,
            "local tag does not belong to this archived Work Item's finish commit",
        ));
    }
    Ok(TargetWitness {
        delegation,
        delegation_path: repository_relative_path(root, &path),
        manifest_digest: digest_json(&manifest).map_err(|error| refuse(root, error.to_string()))?,
        finish,
        local_tag,
        approval,
        owner,
        physical_checkout: readback::physical_checkout(root)?,
    })
}

fn observe(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    witness: &TargetWitness,
    provider: Option<&dyn DelegatedReopenObservationPort>,
) -> Result<DelegatedReopenObservation, ObserverError> {
    let provider = provider.ok_or_else(|| refuse(root, "delegated reopen provider unavailable: no trusted adapter configured for the approved target"))?;
    let destination = target.destination();
    if provider.configured_destination() != &destination {
        return Err(refuse(
            root,
            "delegated reopen provider target mismatch; no observation sent",
        ));
    }
    let unavailable = |failure| {
        let reason = match failure {
            DelegatedObservationUnavailable::CapabilityUnavailable => "capability unavailable",
            DelegatedObservationUnavailable::AuthorizationUnavailable => {
                "authorization unavailable"
            }
            DelegatedObservationUnavailable::ConnectivityUnknown => "connectivity unknown",
            DelegatedObservationUnavailable::ResponseUnknown => "response unknown",
        };
        refuse(
            root,
            format!(
                "configured delegated reopen provider observation unavailable: {reason}; no CI failure assumed"
            ),
        )
    };
    if provider.identify_destination().map_err(unavailable)? != destination {
        return Err(refuse(
            root,
            "trusted provider identity does not match the authorized destination; no further observation made",
        ));
    }
    let mut observed = provider.observe(target).map_err(unavailable)?;
    if observed.destination != destination
        || observed.archive_head != target.archive_head
        || observed.release_tag != target.release_tag
        || !observed.release_absent
        || !git_commit(&observed.base_commit)
        || observed
            .tag_commit
            .as_ref()
            .is_some_and(|commit| *commit != witness.finish)
        || !observed.complete_ci
        || observed.runs.is_empty()
        || observed.runs.len() > 32
    {
        return Err(refuse(
            root,
            "provider observation does not establish the exact authorized target and complete release/CI state",
        ));
    }
    normalize_authoritative_ci(root, target, &mut observed)?;
    let default_tip = observed
        .same_project_default_tip
        .as_deref()
        .filter(|tip| git_commit(tip))
        .ok_or_else(|| {
            refuse(
                root,
                "same-project default safety is unknown; no archive mutation permitted",
            )
        })?;
    for tip in [&observed.base_commit, default_tip] {
        if archive_is_on_default_branch(root, wi, tip)? {
            return Err(refuse(
                root,
                "archive is already merged into the approved base or same-project default; use authorized successor recovery",
            ));
        }
    }
    Ok(observed)
}

fn normalize_authoritative_ci(
    root: &Path,
    target: &DelegatedReopenTargetIntent,
    observed: &mut DelegatedReopenObservation,
) -> Result<(), ObserverError> {
    observed
        .runs
        .sort_unstable_by_key(|run| (run.sequence, run.attempt));
    let mut sequences = BTreeMap::new();
    let mut ids = BTreeMap::new();
    for run in &observed.runs {
        if run.provider_repository_id != target.provider_repository_id
            || run.selector != target.ci_selector
        {
            return Err(refuse(
                root,
                "provider CI is not the authorized project and logical selector",
            ));
        }
        if run.head != target.archive_head {
            return Err(refuse(
                root,
                "provider CI run differs from the exact archived HEAD",
            ));
        }
        if run.sequence == 0
            || run.attempt == 0
            || !safe_identifier(&run.run_id)
            || sequences
                .insert(run.sequence, &run.run_id)
                .is_some_and(|prior| prior != &run.run_id)
            || ids
                .insert(&run.run_id, run.sequence)
                .is_some_and(|prior| prior != run.sequence)
        {
            return Err(refuse(
                root,
                "provider CI run ordering or identity is ambiguous",
            ));
        }
    }
    if observed
        .runs
        .windows(2)
        .any(|pair| pair[0].sequence == pair[1].sequence && pair[0].attempt == pair[1].attempt)
    {
        return Err(refuse(
            root,
            "provider authoritative CI run attempt is ambiguous",
        ));
    }
    let latest = observed
        .runs
        .last()
        .ok_or_else(|| refuse(root, "authorized CI has no current attempt"))?;
    if latest.run_id != observed.authoritative_attempt.run_id
        || latest.sequence != observed.authoritative_attempt.sequence
        || latest.attempt != observed.authoritative_attempt.attempt
    {
        return Err(refuse(
            root,
            "provider authoritative CI attempt is stale or unknown",
        ));
    }
    match latest.state {
        DelegatedReopenRunState::Failed | DelegatedReopenRunState::TimedOut => Ok(()),
        DelegatedReopenRunState::Running => Err(refuse(
            root,
            "authorized target CI is still running; no CI failure assumed",
        )),
        DelegatedReopenRunState::Unknown => Err(refuse(
            root,
            "authorized target CI result unknown; no CI failure assumed",
        )),
        DelegatedReopenRunState::Passed | DelegatedReopenRunState::Cancelled => Err(refuse(
            root,
            "authorized target has no verified terminal CI failure",
        )),
    }
}

fn decision(
    root: &Path,
    target: &DelegatedReopenTargetIntent,
    witness: &TargetWitness,
    observed: &DelegatedReopenObservation,
    runtime: &RuntimeContext,
    decided_at: &str,
) -> Result<Value, ObserverError> {
    let observed_digest = digest_json(observed).map_err(|error| refuse(root, error.to_string()))?;
    let attempt = &observed.authoritative_attempt;
    let evidence = CiEvidence {
        provider: target.target.provider.clone(),
        provider_origin: target.provider_origin.clone(),
        provider_repository_id: target.provider_repository_id.clone(),
        selector: target.ci_selector.clone(),
        head: target.archive_head.clone(),
        run_id: attempt.run_id.clone(),
        sequence: attempt.sequence,
        attempt: attempt.attempt,
    };
    let delegation = &witness.delegation;
    Ok(json!({
        "schemaVersion":1, "decisionId":"work-item-reopen",
        "workItemId":target.work_item_id, "repositoryId":target.repository_id,
        "archiveManifestDigest":witness.manifest_digest,
        "trigger":"hosted_ci_failure", "failureEvidenceRefs":[],
        "releaseTag":target.release_tag, "actor":"runtime:delegated-reopen",
        "authoritySource":format!("{}@{} (delegated by {}: {})", witness.delegation_path,
            target.delegation_digest, delegation.actor, delegation.authority_source),
        "reason":format!("Reopen after verified CI failure for commit {} on the authorized target", target.archive_head),
        "resumeCondition":"Repair and re-verify the same Work Item; no ref, tag or Release is modified.",
        "decidedAt":decided_at, "runtimeVersion":runtime.runtime_version, "runtimeDigest":runtime.runtime_digest,
        "delegation": {
            "path":witness.delegation_path, "digest":target.delegation_digest,
            "actor":delegation.actor, "authoritySource":delegation.authority_source,
            "decidedAt":delegation.decided_at, "expiresAt":delegation.expires_at,
            "maxReopens":delegation.max_reopens, "headCommit":target.archive_head,
            "targetAuthorization":witness.approval, "observationDigest":observed_digest,
            "ownerReview":witness.owner.receipt_digest, "ciEvidence":evidence,
            "checkoutIdentity":witness.physical_checkout,
            "targetIntentDigest":digest_json(target).map_err(|error| refuse(root, error.to_string()))?,
        },
    }))
}

fn canonical_root(root: &Path, wi: &str) -> Result<PathBuf, ObserverError> {
    validate_work_item_id(wi)?;
    fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })
}

fn same_witness(
    before: &TargetWitness,
    current: &TargetWitness,
    exact_decision_approval: bool,
) -> bool {
    exact_delegated_reopen_witness!(
        before.approval == current.approval,
        before.physical_checkout == current.physical_checkout,
        before.owner == current.owner,
        before.manifest_digest == current.manifest_digest,
        before.finish == current.finish,
        before.local_tag == current.local_tag,
        exact_decision_approval
    )
}

pub fn prepare_delegated_archived_reopen_with_observer(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
    provider: Option<&dyn DelegatedReopenObservationPort>,
) -> Result<DelegatedReopenPlan, ObserverError> {
    let root = canonical_root(root, wi)?;
    let witness = local_witness(&root, wi, target, runtime, caller)?;
    let observed = observe(&root, wi, target, &witness, provider)?;
    let input = decision(&root, target, &witness, &observed, runtime, &now())?;
    let plan = task_authorization::plan_exact_archived_recovery(
        &root,
        wi,
        &value(&root, exact_request(input.clone()))?,
        runtime,
    )?;
    if !same_witness(
        &witness,
        &local_witness(&root, wi, target, runtime, caller)?,
        true,
    ) {
        return Err(refuse(
            &root,
            "delegated reopen target changed during preparation",
        ));
    }
    Ok(DelegatedReopenPlan {
        decision_bytes: canonical_json(&input).map_err(|error| refuse(&root, error.to_string()))?,
        approval_plan: plan,
    })
}

fn verify_frozen_checkout(root: &Path, input: &Value) -> Result<(), ObserverError> {
    if input["delegation"]["checkoutIdentity"] != json!(readback::physical_checkout(root)?) {
        return Err(refuse(
            root,
            "strict delegated reopen belongs to a different physical checkout or Git-admin identity",
        ));
    }
    Ok(())
}

pub fn resume_delegated_archived_reopen_with_observer(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    decision_bytes: &[u8],
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
    provider: Option<&dyn DelegatedReopenObservationPort>,
) -> Result<Value, ObserverError> {
    let root = canonical_root(root, wi)?;
    if decision_bytes.len() > 128 * 1024 {
        return Err(refuse(
            &root,
            "delegated reopen decision exceeds the exact input limit",
        ));
    }
    let input: Value =
        serde_json::from_slice(decision_bytes).map_err(|error| refuse(&root, error.to_string()))?;
    if canonical_json(&input).map_err(|error| refuse(&root, error.to_string()))? != decision_bytes {
        return Err(refuse(
            &root,
            "delegated reopen decision bytes must be canonical",
        ));
    }
    let typed: ReopenDecision =
        serde_json::from_value(input.clone()).map_err(|error| refuse(&root, error.to_string()))?;
    validate_decision(&root, wi, &typed, runtime, true)?;
    let target_digest = digest_json(target).map_err(|error| refuse(&root, error.to_string()))?;
    if input["delegation"]["targetIntentDigest"] != json!(target_digest) {
        return Err(refuse(
            &root,
            "decision does not bind the exact approved target intent",
        ));
    }
    verify_frozen_checkout(&root, &input)?;
    if let Some(prior) = readback::replay(&root, wi, target, &input, runtime, caller)? {
        return Ok(prior);
    }
    let witness = local_witness(&root, wi, target, runtime, caller)?;
    let req = exact_request(input.clone());
    let approved =
        task_authorization::require_strict_archived_recovery(&root, wi, &req, runtime, caller)?;
    if input["delegation"]["targetAuthorization"] != json!(witness.approval) {
        return Err(refuse(
            &root,
            "decision does not bind the independently approved delegated target",
        ));
    }
    let observed = observe(&root, wi, target, &witness, provider)?;
    if decision(
        &root,
        target,
        &witness,
        &observed,
        runtime,
        &typed.decided_at,
    )? != input
    {
        return Err(refuse(
            &root,
            "delegated reopen evidence drift: preserve the archived Work Item",
        ));
    }
    let recheck = || {
        let current = local_witness(&root, wi, target, runtime, caller)?;
        let current_approval =
            task_authorization::require_strict_archived_recovery(&root, wi, &req, runtime, caller)?;
        if !same_witness(&witness, &current, approved == current_approval) {
            return Err(refuse(
                &root,
                "delegated reopen target drift before archive mutation",
            ));
        }
        Ok(())
    };
    let base_ref = format!("refs/heads/{}", target.target.base_branch);
    reopen_with_hook(
        &root,
        wi,
        &input,
        runtime,
        Some(caller),
        ReopenExecution {
            hook: &|_| Ok(()),
            delegated: true,
            observer: ReopenObserver::Prepared(PreparedReopenExecution {
                repository: &target.target.repository,
                base_ref: &base_ref,
                base_commit: &observed.base_commit,
                finish: &witness.finish,
                same_project_default_tip: observed.same_project_default_tip.as_deref(),
                authorization: &approved,
                recheck: &recheck,
            }),
        },
    )
}
