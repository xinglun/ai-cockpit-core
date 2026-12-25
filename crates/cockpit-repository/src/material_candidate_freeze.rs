#[path = "material_candidate_binding_rule.rs"]
mod binding_rule;
#[path = "material_candidate_first_publication_rule.rs"]
mod first_publication_rule;

use super::{Contract, Digest, ObserverError, Path};
use binding_rule::{
    advanced_candidate_custody_matches, may_preserve_after_capture, may_replay_published_candidate,
};
use cockpit_core::ActiveWorkItemSummaryState;
use cockpit_git::{
    GitRepository, LocalCandidateFreeze, LocalCandidateReadback, LocalStagedCandidate,
};
use first_publication_rule::{
    candidate_checkpoint_matches, exact_native_candidate_custody_observation,
    may_begin_first_candidate_publication, may_persist_first_candidate_receipt,
};
use serde_json::Value;

pub(crate) const MATERIAL_DIRTY_PREREQUISITE: &str = "material_candidate_not_committed";
pub(crate) use cockpit_protocol::FREEZE_LOCAL_CANDIDATE_ACTION as FREEZE_ACTION;

fn refusal(root: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: root.into(),
        message: message.into(),
    }
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct LocalCandidateCheckpoint {
    schema_version: u32,
    repository_id: String,
    work_item_id: String,
    contract_digest: String,
    snapshot_digest: String,
    checkpoint_at: String,
    runtime: RuntimeContext,
    worktree: std::path::PathBuf,
    worktree_identity: [u64; 2],
    git_dir: std::path::PathBuf,
    git_dir_identity: [u64; 2],
    common_dir: std::path::PathBuf,
    common_dir_identity: [u64; 2],
    branch_ref: String,
    parent: String,
}

fn directory_identity(path: &Path) -> Option<[u64; 2]> {
    use cap_fs_ext::MetadataExt;
    let (parent, name) = (path.parent()?, path.file_name()?);
    let parent = cap_std::fs::Dir::open_ambient_dir(parent, cap_std::ambient_authority()).ok()?;
    let dir =
        super::evidence_store::open_cap_directory_nofollow_strict(&parent, name.to_str()?, path)
            .ok()?;
    let metadata = dir.dir_metadata().ok()?;
    (metadata.ino() != 0 && metadata.is_dir()).then(|| [metadata.dev(), metadata.ino()])
}

pub(crate) struct LocalCandidateCheckpointInput<'a> {
    pub(crate) contract: &'a Contract,
    pub(crate) contract_digest: &'a str,
    pub(crate) snapshot: &'a cockpit_git::RepositorySnapshot,
    pub(crate) snapshot_digest: &'a str,
    pub(crate) checkpoint_at: &'a str,
    pub(crate) runtime: &'a RuntimeContext,
}

pub(crate) fn observe_before_edit_checkpoint(
    root: &Path,
    input: LocalCandidateCheckpointInput<'_>,
) -> Result<Option<Value>, ObserverError> {
    cockpit_git::with_read_only_observation(|| {
        let git =
            GitRepository::discover(root).map_err(|error| refusal(root, error.to_string()))?;
        let topology = git
            .topology()
            .map_err(|error| refusal(root, error.to_string()))?;
        if topology.worktree_path != root {
            return Err(refusal(
                root,
                "checkpoint must observe the exact worktree root",
            ));
        }
        if topology.kind == cockpit_git::GitTopologyKind::PrimaryWorktree {
            return Ok(None);
        }
        let branch = topology.branch.as_ref().ok_or_else(|| {
            refusal(root, "checkpoint requires the named linked topic before editing; return to its branch and retry checkpoint")
        })?;
        let parent = topology
            .head
            .as_ref()
            .filter(|_| topology.head == input.snapshot.head)
            .ok_or_else(|| {
                refusal(
                    root,
                    "checkpoint HEAD changed; refresh the preflight for the same work item",
                )
            })?;
        if input
            .snapshot
            .changed_paths
            .iter()
            .any(|path| !path.starts_with(".ai/"))
            || input.contract.repository_snapshot_digest.to_string() != input.snapshot_digest
        {
            return Err(refusal(
                root,
                "checkpoint requires the clean source and exact pre-edit snapshot; keep existing changes and recover at checkpoint",
            ));
        }
        let identity = |path: &Path| {
            directory_identity(path).ok_or_else(|| {
            refusal(path, "checkpoint could not prove worktree ownership; keep the source and retry the same step when its identity is verifiable")
        })
        };
        let proof = LocalCandidateCheckpoint {
            schema_version: 1,
            repository_id: input.contract.repository_id.clone(),
            work_item_id: input.contract.work_item_id.clone(),
            contract_digest: input.contract_digest.to_owned(),
            snapshot_digest: input.snapshot_digest.to_owned(),
            checkpoint_at: input.checkpoint_at.to_owned(),
            runtime: input.runtime.clone(),
            worktree_identity: identity(&topology.worktree_path)?,
            git_dir_identity: identity(&topology.git_dir)?,
            common_dir_identity: identity(&topology.common_dir)?,
            worktree: topology.worktree_path,
            git_dir: topology.git_dir,
            common_dir: topology.common_dir,
            branch_ref: format!("refs/heads/{branch}"),
            parent: parent.to_owned(),
        };
        serde_json::to_value(proof)
            .map(Some)
            .map_err(|error| refusal(root, error.to_string()))
    })
}

fn require_checkpoint_ownership(
    root: &Path,
    contract: &Contract,
    contract_digest: &Digest,
    summary: &Value,
    topology: &cockpit_git::GitTopology,
    parent: &str,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    let local = summary.get("localCandidateCheckpoint");
    if let Some(value) = local {
        let proof: LocalCandidateCheckpoint = serde_json::from_value(value.clone())
            .map_err(|_| refusal(root, "the native local candidate checkpoint is malformed"))?;
        if proof.schema_version != 1
            || proof.repository_id != contract.repository_id
            || proof.work_item_id != contract.work_item_id
            || proof.contract_digest != contract_digest.to_string()
            || summary["checkpointContractDigest"] != proof.contract_digest
            || summary["checkpointRepositorySnapshotDigest"] != proof.snapshot_digest
            || summary["checkpointAt"] != proof.checkpoint_at
            || proof.runtime != *runtime
            || topology.kind != cockpit_git::GitTopologyKind::LinkedWorktree
            || proof.worktree != topology.worktree_path
            || proof.git_dir != topology.git_dir
            || proof.common_dir != topology.common_dir
            || topology
                .branch
                .as_ref()
                .is_none_or(|branch| proof.branch_ref != format!("refs/heads/{branch}"))
            || proof.parent != parent
            || directory_identity(&topology.worktree_path) != Some(proof.worktree_identity)
            || directory_identity(&topology.git_dir) != Some(proof.git_dir_identity)
            || directory_identity(&topology.common_dir) != Some(proof.common_dir_identity)
        {
            return Err(refusal(
                root,
                "the native before-edit checkpoint does not identify this exact topic, parent and worktree; preserve the staged source and use an explicitly authorized successor if the location or parent changed",
            ));
        }
    }
    require_current_candidate_resource_context(root, contract, topology, local.is_some())
}

fn require_current_candidate_resource_context(
    root: &Path,
    contract: &Contract,
    topology: &cockpit_git::GitTopology,
    native_checkpoint_owned: bool,
) -> Result<(), ObserverError> {
    if let Some(resource) =
        super::effective_resource_context(root, &contract.work_item_id, contract)?
    {
        if resource.branch != topology.branch.as_deref().unwrap_or_default()
            || std::fs::canonicalize(Path::new(&resource.worktree))
                .ok()
                .as_ref()
                != Some(&topology.worktree_path)
        {
            return Err(refusal(
                root,
                "the existing resource binding identifies another branch or worktree; retain the staged source",
            ));
        }
    } else if !native_checkpoint_owned {
        return Err(refusal(
            root,
            "candidate worktree ownership is not durably bound; retain the staged candidate and use an approved exact worktree binding, not another preflight or an inferred owner",
        ));
    }
    Ok(())
}

fn checkpoint_digest(root: &Path, summary: &Value) -> Result<Digest, ObserverError> {
    let checkpoint = serde_json::json!({
        "createdAt": summary["checkpointAt"],
        "contract": summary["checkpointContractDigest"],
        "snapshot": summary["checkpointRepositorySnapshotDigest"],
        "typed": summary["checkpointEvidence"],
        "local": summary["localCandidateCheckpoint"],
    });
    cockpit_protocol::digest_json(&checkpoint).map_err(|error| refusal(root, error.to_string()))
}

pub(crate) fn staged_candidate_ready(
    root: &Path,
    contract: &Contract,
    contract_digest: &Digest,
    summary: &Value,
    runtime: &RuntimeContext,
) -> Result<LocalStagedCandidate, ObserverError> {
    validate_before_edit_checkpoint(root, contract, contract_digest, summary)?;
    let git = GitRepository::discover(root).map_err(|error| refusal(root, error.to_string()))?;
    let staged = git
        .local_staged_candidate()
        .map_err(|error| refusal(root, error.to_string()))?;
    validate_staged_candidate_holding(
        root,
        contract,
        contract_digest,
        summary,
        runtime,
        &git,
        &staged,
    )?;
    Ok(staged)
}

fn validate_before_edit_checkpoint(
    root: &Path,
    contract: &Contract,
    contract_digest: &Digest,
    summary: &Value,
) -> Result<(), ObserverError> {
    if summary["state"].as_str() != Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
        || summary["workItemId"] != contract.work_item_id
        || summary["repositoryId"] != contract.repository_id
        || summary["checkpointCount"] != 1
        || summary["checkpointRepositorySnapshotDigest"]
            != contract.repository_snapshot_digest.to_string()
        || !summary["checkpointAt"]
            .as_str()
            .is_some_and(|value| chrono::DateTime::parse_from_rfc3339(value).is_ok())
        || summary["checkpointContractDigest"] != contract_digest.to_string()
        || !summary["checkpointRepositorySnapshotDigest"]
            .as_str()
            .is_some_and(|value| value.parse::<Digest>().is_ok())
    {
        return Err(refusal(
            root,
            "the current work item requires its exact before-edit checkpoint",
        ));
    }
    Ok(())
}

fn validate_staged_candidate_holding(
    root: &Path,
    contract: &Contract,
    contract_digest: &Digest,
    summary: &Value,
    runtime: &RuntimeContext,
    git: &GitRepository,
    staged: &LocalStagedCandidate,
) -> Result<(), ObserverError> {
    if contract.checkpoint_policy.is_some() {
        let before = summary["checkpointEvidence"]
            .as_array()
            .and_then(|entries| entries.iter().find(|entry| entry["stage"] == "before_edit"))
            .cloned()
            .ok_or_else(|| refusal(root, "typed before-edit checkpoint is missing"))?;
        let proof: cockpit_protocol::CheckpointEvidence = serde_json::from_value(before)
            .map_err(|_| refusal(root, "typed before-edit checkpoint is malformed"))?;
        if proof.validate_shape().is_err()
            || !proof.recorded
            || proof.repository_id != contract.repository_id
            || proof.work_item_id != contract.work_item_id
            || proof.contract_hash != contract_digest.to_string()
            || proof.repository_snapshot_digest != contract.repository_snapshot_digest
        {
            return Err(refusal(
                root,
                "typed before-edit checkpoint is not bound to this source and Contract",
            ));
        }
    }
    require_checkpoint_ownership(
        root,
        contract,
        contract_digest,
        summary,
        &staged.topology,
        &staged.parent,
        runtime,
    )?;
    let primary = super::tracked_development_base::project_checkout(root)?;
    let primary_git =
        GitRepository::discover(&primary).map_err(|error| refusal(root, error.to_string()))?;
    let primary_branch = primary_git
        .topology()
        .map_err(|error| refusal(root, error.to_string()))?
        .branch
        .ok_or_else(|| refusal(root, "the primary branch is unavailable"))?;
    let base = super::tracked_development_base::configured_development_base(root)?;
    if staged.topology.branch.as_deref() == Some(primary_branch.as_str())
        || base
            .as_ref()
            .is_some_and(|base| staged.topology.branch.as_deref() == Some(base.branch.as_str()))
        || !git
            .is_ancestor_bounded(&contract.base_revision, &staged.parent, 1024 * 1024)
            .map_err(|error| refusal(root, error.to_string()))?
    {
        return Err(refusal(
            root,
            "candidate is not on the exact local topic descended from this Contract",
        ));
    }
    if staged.staged_paths.iter().any(|path| {
        !super::declared_scope_allows_path(&contract.scope, &contract.out_of_scope, path)
    }) {
        return Err(refusal(
            root,
            "leave out staged paths not covered by the Contract; no files were staged or written",
        ));
    }
    Ok(())
}

use cockpit_git::{
    LocalCandidateIdentity, LocalCandidateReservation, LocalCandidateReservationCleanup,
};
use cockpit_protocol::{
    LocalMaterialCandidateBinding, LocalMaterialCandidatePlan, LocalMaterialCandidateReceipt,
    LocalMaterialCandidateReservationCleanup, RuntimeContext, TaskAuthorizationCaller,
};

fn exact_active_candidate(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    message: &str,
) -> Result<
    (
        LocalMaterialCandidatePlan,
        LocalStagedCandidate,
        LocalCandidateIdentity,
        bool,
    ),
    ObserverError,
> {
    super::validate_work_item_id(work_item_id)?;
    if message.trim().is_empty()
        || message.trim() != message
        || message.contains(char::from(13))
        || message.len() > 2048
        || message.contains(char::from(0))
    {
        return Err(refusal(
            root,
            "a bounded nonempty commit message is required",
        ));
    }
    let admission = super::require_current_action_admission_with_caller(
        root,
        work_item_id,
        FREEZE_ACTION,
        runtime,
        caller,
    )?;
    let advisory_unavailable = admission
        .issues
        .iter()
        .any(|issue| issue.code == super::lifecycle::VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE);
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let contract = super::read_contract(&contract_path)?;
    let contract_digest = super::contract_digest(&contract_path)?;
    let summary = super::read_json(&summary_path)?;
    let staged = staged_candidate_ready(root, &contract, &contract_digest, &summary, runtime)?;
    super::task_authorization::require_local_candidate_eligibility(
        root,
        &contract,
        runtime,
        &staged.staged_paths,
    )?;
    let git = GitRepository::discover(root).map_err(|error| refusal(root, error.to_string()))?;
    let identity = git
        .local_candidate_identity(&staged.topology)
        .map_err(|error| refusal(root, error.to_string()))?;
    let binding = LocalMaterialCandidateBinding {
        schema_version: 1,
        repository_id: contract.repository_id,
        work_item_id: work_item_id.into(),
        contract_digest,
        checkpoint_digest: checkpoint_digest(root, &summary)?,
        admission_digest: admission.admission_digest,
        runtime_digest: runtime.runtime_digest.clone(),
        git_worktree: staged.topology.worktree_path.clone(),
        git_dir: staged.topology.git_dir.clone(),
        git_common_dir: staged.topology.common_dir.clone(),
        branch_ref: staged.branch_ref.clone(),
        parent: staged.parent.clone(),
        staged_index_digest: staged
            .index_digest
            .parse()
            .map_err(|_| refusal(root, "malformed observed staged tree digest"))?,
        staged_paths: staged.staged_paths.clone(),
        git_author: identity.author.clone(),
        git_committer: identity.committer.clone(),
        commit_message: message.into(),
    };
    let plan_digest = cockpit_protocol::digest_json(&binding)
        .map_err(|error| refusal(root, error.to_string()))?;
    Ok((
        LocalMaterialCandidatePlan {
            binding,
            plan_digest,
        },
        staged,
        identity,
        advisory_unavailable,
    ))
}

fn candidate_plan_mismatch_message(
    current: &LocalMaterialCandidateBinding,
    requested: &LocalMaterialCandidateBinding,
    prepared: bool,
    advisory_unavailable: bool,
) -> &'static str {
    if prepared && advisory_unavailable && current.admission_digest != requested.admission_digest {
        let mut candidate = current.clone();
        candidate.admission_digest = requested.admission_digest.clone();
        if candidate == *requested {
            return "the current exact candidate binding differs while supplementary verification history is unavailable; preserve the prepared plan, branch, and index, then retry the same plan after history is readable and revalidated; if the mismatch remains, inspect and refresh the plan without changing the branch or index";
        }
    }
    "candidate plan changed; refresh it without changing the branch or index"
}

pub fn plan_local_material_candidate(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    message: &str,
) -> Result<LocalMaterialCandidatePlan, ObserverError> {
    super::lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        exact_active_candidate(root, work_item_id, runtime, caller, message)
            .map(|(plan, _, _, _)| plan)
    })
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreparedLocalCandidate {
    plan_digest: Digest,
    revision: String,
    tree: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_custody_digest: Option<Digest>,
}

impl PreparedLocalCandidate {
    fn observe_native_custody(
        &self,
        topology: &cockpit_git::GitTopology,
        holding: &cap_std::fs::Dir,
        summary: &Value,
        runtime: &RuntimeContext,
    ) -> Option<Digest> {
        use cap_fs_ext::MetadataExt;
        let proof_value = summary.get("localCandidateCheckpoint")?;
        let proof: LocalCandidateCheckpoint = serde_json::from_value(proof_value.clone()).ok()?;
        let directory = holding.dir_metadata().ok()?;
        if !exact_native_candidate_custody_observation!(
            &proof.runtime,
            runtime,
            directory_identity(&topology.worktree_path),
            proof.worktree_identity,
            directory_identity(&topology.git_dir),
            proof.git_dir_identity,
            directory_identity(&topology.common_dir),
            proof.common_dir_identity,
            [directory.dev(), directory.ino()],
            PartialEq::eq
        ) {
            return None;
        }
        cockpit_protocol::digest_json(&serde_json::json!({
            "domain": "cockpit-material-candidate-native-custody-v1",
            "planDigest": self.plan_digest,
            "revision": self.revision,
            "tree": self.tree,
            "beforeEdit": proof_value,
        }))
        .ok()
    }
}

fn candidate_receipt(
    work_item_id: &str,
    prepared: &PreparedLocalCandidate,
    replayed: bool,
) -> LocalMaterialCandidateReceipt {
    LocalMaterialCandidateReceipt {
        schema_version: 1,
        work_item_id: work_item_id.into(),
        plan_digest: prepared.plan_digest.clone(),
        commit: prepared.revision.clone(),
        replayed,
        next_action: "run_preflight".into(),
        reservation_cleanup: None,
    }
}

pub fn freeze_local_material_candidate(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    requested: &LocalMaterialCandidatePlan,
) -> Result<LocalMaterialCandidateReceipt, ObserverError> {
    super::validate_work_item_id(work_item_id)?;
    let root = std::fs::canonicalize(root).map_err(|error| refusal(root, error.to_string()))?;
    let _lock = super::lifecycle_lock_guard::acquire(&root, work_item_id)?;
    let git = GitRepository::discover(&root).map_err(|error| refusal(&root, error.to_string()))?;
    let topology = git
        .topology()
        .map_err(|error| refusal(&root, error.to_string()))?;
    let binding = &requested.binding;
    if topology.kind != cockpit_git::GitTopologyKind::LinkedWorktree
        || topology.git_dir != binding.git_dir
        || topology.common_dir != binding.git_common_dir
        || topology.worktree_path != binding.git_worktree
        || binding.repository_id != super::repository_id(&root).to_string()
        || binding.work_item_id != work_item_id
        || binding.runtime_digest != runtime.runtime_digest
        || super::contract_digest(
            &root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.contract.json")),
        )? != binding.contract_digest
        || cockpit_protocol::digest_json(binding)
            .map_err(|error| refusal(&root, error.to_string()))?
            != requested.plan_digest
    {
        return Err(refusal(
            &root,
            "the supplied candidate binding does not identify this active local Work Item and Runtime",
        ));
    }
    super::task_authorization::require_task_caller(
        &root,
        work_item_id,
        FREEZE_ACTION,
        runtime,
        caller,
    )?;
    let holding =
        cap_std::fs::Dir::open_ambient_dir(&topology.git_dir, cap_std::ambient_authority())
            .map_err(|error| refusal(&root, error.to_string()))?;
    let digest = requested.plan_digest.to_string();
    let name = format!(
        "cockpit-material-candidate-{}.json",
        digest.trim_start_matches("sha256:")
    );
    let path = topology.git_dir.join(&name);
    let prior = match super::read_cap_file_nofollow_bounded(&holding, &name, &path, 4096) {
        Ok(bytes) => {
            let record: PreparedLocalCandidate = serde_json::from_slice(&bytes)
                .map_err(|error| refusal(&root, error.to_string()))?;
            if record.plan_digest != requested.plan_digest {
                return Err(refusal(
                    &root,
                    "the local prepared record does not match this exact plan",
                ));
            }
            Some(record)
        }
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            None
        }
        Err(error) => return Err(error),
    };
    let active = root.join(".ai/work-items/active");
    let contract = super::read_contract(&active.join(format!("{work_item_id}.contract.json")))?;
    let summary = super::read_json(&active.join(format!("{work_item_id}.summary.json")))?;
    if binding.staged_paths.iter().any(|path| {
        !super::declared_scope_allows_path(&contract.scope, &contract.out_of_scope, path)
    }) {
        return Err(refusal(
            &root,
            "the candidate plan no longer matches this Work Item's checkpoint or scope",
        ));
    }
    let checkpoint_state = summary["state"]
        .as_str()
        .and_then(ActiveWorkItemSummaryState::from_wire);
    let observed_checkpoint_digest =
        if checkpoint_state == Some(ActiveWorkItemSummaryState::Checkpointed) {
            Some(checkpoint_digest(&root, &summary)?)
        } else {
            None
        };
    let exact_checkpoint = candidate_checkpoint_matches!(
        checkpoint_state,
        ActiveWorkItemSummaryState::Checkpointed,
        observed_checkpoint_digest.as_ref(),
        &binding.checkpoint_digest,
        PartialEq::eq
    );
    if exact_checkpoint {
        require_checkpoint_ownership(
            &root,
            &contract,
            &binding.contract_digest,
            &summary,
            &topology,
            &binding.parent,
            runtime,
        )?;
    }
    super::task_authorization::require_local_candidate_eligibility(
        &root,
        &contract,
        runtime,
        &binding.staged_paths,
    )?;
    let identity = LocalCandidateIdentity {
        author: binding.git_author.clone(),
        committer: binding.git_committer.clone(),
    };
    let reservation = LocalCandidateReservation {
        plan_digest: requested.plan_digest.as_str(),
        file_identity: local_git_file_identity,
    };
    let observes_published = |prior: &PreparedLocalCandidate| {
        git.observes_exact_local_candidate(LocalCandidateReadback {
            expected_branch: &binding.branch_ref,
            revision: &prior.revision,
            parent: &binding.parent,
            tree: &prior.tree,
            identity: &identity,
            index_digest: binding.staged_index_digest.as_str(),
            message: &binding.commit_message,
        })
    };
    let observes_advanced_custody = |prior: &PreparedLocalCandidate, summary: &Value| {
        advanced_candidate_custody_matches!(
            summary["state"]
                .as_str()
                .and_then(ActiveWorkItemSummaryState::from_wire),
            ActiveWorkItemSummaryState::Checkpointed,
            ActiveWorkItemSummaryState::FinishReady,
            summary["checkpointCount"],
            1,
            summary["checkpointAt"],
            summary["localCandidateCheckpoint"]["checkpointAt"],
            summary["checkpointContractDigest"],
            binding.contract_digest.as_str(),
            prior.native_custody_digest.as_ref(),
            prior
                .observe_native_custody(&topology, &holding, summary, runtime)
                .as_ref()
        )
    };
    if let Some(prior) = &prior
        && may_replay_published_candidate!(
            exact_checkpoint,
            observes_advanced_custody(prior, &summary),
            observes_published(prior).map_err(|error| refusal(&root, error.to_string()))?
        )
    {
        let mut receipt = candidate_receipt(work_item_id, prior, true);
        if !exact_checkpoint {
            require_current_candidate_resource_context(&root, &contract, &topology, true)?;
            receipt.next_action = "refresh_status".into();
        }
        let cleanup =
            git.reconcile_replayed_local_candidate_reservation_with(&topology, reservation, || {
                if !exact_checkpoint {
                    let reobserve = || -> Result<bool, ObserverError> {
                        super::task_authorization::require_task_caller(
                            &root,
                            work_item_id,
                            FREEZE_ACTION,
                            runtime,
                            caller,
                        )?;
                        let path = active.join(format!("{work_item_id}.contract.json"));
                        if super::contract_digest(&path)? != binding.contract_digest {
                            return Ok(false);
                        }
                        let latest = super::read_contract(&path)?;
                        require_current_candidate_resource_context(
                            &root, &latest, &topology, true,
                        )?;
                        let observed: PreparedLocalCandidate =
                            serde_json::from_slice(&super::read_cap_file_nofollow_bounded(
                                &holding,
                                &name,
                                &topology.git_dir.join(&name),
                                4096,
                            )?)
                            .map_err(|error| refusal(&root, error.to_string()))?;
                        if observed != *prior {
                            return Ok(false);
                        }
                        super::task_authorization::require_local_candidate_eligibility(
                            &root,
                            &latest,
                            runtime,
                            &binding.staged_paths,
                        )?;
                        let summary =
                            super::read_json(&active.join(format!("{work_item_id}.summary.json")))?;
                        Ok(observes_advanced_custody(prior, &summary))
                    };
                    if !reobserve()
                        .map_err(|error| cockpit_git::GitError::Command(error.to_string()))?
                    {
                        return Ok(false);
                    }
                }
                observes_published(prior)
            });
        receipt.reservation_cleanup = match cleanup {
            Ok(LocalCandidateReservationCleanup::Settled) => None,
            Ok(LocalCandidateReservationCleanup::ForeignLockPreserved) => {
                Some(LocalMaterialCandidateReservationCleanup::ForeignLockPreserved)
            }
            Ok(LocalCandidateReservationCleanup::OwnershipUnverified) => {
                Some(LocalMaterialCandidateReservationCleanup::OwnershipUnverified)
            }
            Err(_) => Some(LocalMaterialCandidateReservationCleanup::Pending),
        };
        return Ok(receipt);
    }
    if !exact_checkpoint {
        return Err(refusal(
            &root,
            "the candidate plan no longer matches this Work Item's checkpoint or scope",
        ));
    }
    let (current, staged, identity, advisory_unavailable) = exact_active_candidate(
        &root,
        work_item_id,
        runtime,
        caller,
        &binding.commit_message,
    )?;
    let exact_current_plan = current == *requested;
    let admitted = if prior.is_none() {
        may_begin_first_candidate_publication!(
            prior.as_ref(),
            checkpoint_state,
            ActiveWorkItemSummaryState::Checkpointed,
            observed_checkpoint_digest.as_ref(),
            &binding.checkpoint_digest,
            &current,
            requested,
            PartialEq::eq
        )
    } else {
        exact_current_plan
    };
    if !admitted {
        let message = candidate_plan_mismatch_message(
            &current.binding,
            binding,
            prior.is_some(),
            advisory_unavailable,
        );
        return Err(refusal(&root, message));
    }
    let primary = super::tracked_development_base::project_checkout(&root)?;
    let mut receipt = None;
    git.freeze_local_staged_candidate(
        LocalCandidateFreeze {
            candidate: &staged,
            identity: &identity,
            primary: &primary,
            commit_message: &binding.commit_message,
            prepared: prior
                .as_ref()
                .map(|record| (record.revision.as_str(), record.tree.as_str())),
        },
        reservation,
        |revision, tree| {
            require_checkpoint_ownership(
                &root,
                &contract,
                &binding.contract_digest,
                &summary,
                &topology,
                &binding.parent,
                runtime,
            )
            .map_err(|error| cockpit_git::GitError::Command(error.to_string()))?;
            super::task_authorization::require_local_candidate_eligibility(
                &root,
                &contract,
                runtime,
                &binding.staged_paths,
            )
            .map_err(|error| cockpit_git::GitError::Command(error.to_string()))?;
            let mut record = PreparedLocalCandidate {
                plan_digest: requested.plan_digest.clone(),
                revision: revision.into(),
                tree: tree.into(),
                native_custody_digest: None,
            };
            if prior.is_none() {
                let native_checkpoint = summary.get("localCandidateCheckpoint");
                let native_custody = if native_checkpoint.is_some() {
                    record.observe_native_custody(&topology, &holding, &summary, runtime)
                } else {
                    None
                };
                if !may_persist_first_candidate_receipt!(
                    prior.as_ref(),
                    checkpoint_state,
                    ActiveWorkItemSummaryState::Checkpointed,
                    observed_checkpoint_digest.as_ref(),
                    &binding.checkpoint_digest,
                    &current,
                    requested,
                    native_checkpoint,
                    &native_custody,
                    PartialEq::eq
                ) {
                    return Err(cockpit_git::GitError::Command(
                        "cannot bind prepared candidate to its native custody".into(),
                    ));
                }
                record.native_custody_digest = native_custody;
                let bytes = serde_json::to_vec(&record)
                    .map_err(|error| cockpit_git::GitError::Command(error.to_string()))?;
                super::evidence_store::write_cap_immutable(&holding, &name, &path, &bytes)
                    .map_err(|error| cockpit_git::GitError::Command(error.to_string()))?;
            }
            receipt = Some(candidate_receipt(work_item_id, &record, false));
            Ok(())
        },
    )
    .map_err(|error| refusal(&root, error.to_string()))?;
    receipt.ok_or_else(|| {
        refusal(
            &root,
            "candidate publication has no exact prepared receipt; inspect status before retrying",
        )
    })
}

fn local_git_file_identity(file: &std::fs::File) -> std::io::Result<[u64; 2]> {
    use cap_fs_ext::MetadataExt;
    let metadata = cap_std::fs::File::from_std(file.try_clone()?).metadata()?;
    Ok([metadata.dev(), metadata.ino()])
}

#[cfg(test)]
mod present_recovery_source_tests {
    use super::read_present_recovery_source;
    use std::fs;

    #[test]
    fn present_recovery_reads_only_bounded_regular_repository_sources() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("source")).unwrap();
        fs::write(root.path().join("source/data.bin"), [0, 255, 128, 10]).unwrap();
        assert_eq!(
            read_present_recovery_source(root.path(), "source/data.bin", 4).unwrap(),
            Some(vec![0, 255, 128, 10])
        );
        assert_eq!(
            read_present_recovery_source(root.path(), "source/deleted.rs", 4).unwrap(),
            None
        );
        assert_eq!(
            read_present_recovery_source(root.path(), "deleted/child.rs", 4).unwrap(),
            None
        );
        for denied in [
            "../outside",
            "./source/data.bin",
            ".ai/records",
            ".git/config",
            "/tmp/file",
            "source//data.bin",
        ] {
            assert!(
                read_present_recovery_source(root.path(), denied, 4).is_err(),
                "{denied}"
            );
        }
        assert!(read_present_recovery_source(root.path(), "source/data.bin", 3).is_err());
        assert!(read_present_recovery_source(root.path(), "source", 4).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn present_recovery_refuses_both_leaf_and_parent_symlinks() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        fs::write(external.path().join("outside"), b"synth").unwrap();
        symlink(external.path(), root.path().join("alias")).unwrap();
        symlink(external.path().join("outside"), root.path().join("leaf")).unwrap();
        assert!(read_present_recovery_source(root.path(), "alias/outside", 16).is_err());
        assert!(read_present_recovery_source(root.path(), "leaf", 16).is_err());
    }
}

#[cfg(test)]
fn read_present_recovery_source(
    root: &Path,
    relative: &str,
    maximum_bytes: u64,
) -> Result<Option<Vec<u8>>, ObserverError> {
    read_present_recovery_file(root, relative, maximum_bytes)
        .map(|file| file.map(|file| file.bytes))
}

fn read_present_recovery_file(
    root: &Path,
    relative: &str,
    maximum_bytes: u64,
) -> Result<Option<PresentRecoveryFile>, ObserverError> {
    let invalid_component = |part: &str| {
        part.is_empty()
            || part == "."
            || part == ".."
            || part.eq_ignore_ascii_case(".git")
            || part.eq_ignore_ascii_case(".ai")
            || part.ends_with(['.', ' '])
            || part.contains(['\\', ':'])
            || part.chars().any(char::is_control)
    };
    if relative.len() > 4096 || relative.split('/').any(invalid_component) {
        return Err(refusal(root, "unsupported recovery source path"));
    }
    let mut directory = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    let mut display = root.to_path_buf();
    let mut components = relative.split('/').peekable();
    while let Some(part) = components.next() {
        display.push(part);
        let metadata = match directory.symlink_metadata(part) {
            Ok(metadata) => metadata,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: display,
                    source,
                });
            }
        };
        if components.peek().is_some() {
            if !metadata.is_dir() {
                return Err(refusal(&display, "recovery parent is not a real directory"));
            }
            directory = super::evidence_store::open_cap_directory_nofollow_strict(
                &directory, part, &display,
            )?;
        } else {
            if !metadata.is_file() {
                return Err(refusal(&display, "recovery source is not a real file"));
            }
            #[cfg(unix)]
            let executable = {
                use cap_std::fs::PermissionsExt;
                metadata.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            let bytes = super::read_cap_file_nofollow_bounded(
                &directory,
                part,
                &display,
                maximum_bytes.min(4 * 1024 * 1024),
            )?;
            return Ok(Some(PresentRecoveryFile { bytes, executable }));
        }
    }
    Err(refusal(root, "unsupported empty recovery source path"))
}

#[cfg(test)]
mod recovery_capture_tests {
    use super::{capture_present_recovery_sources, read_present_recovery_source};
    use std::{fs, path::Path, process::Command};

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn capture_preserves_index_and_worktree_separately_without_mutating_anything() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        git(root, &["init", "-qb", "main"]);
        fs::write(root.join("change.bin"), b"old").unwrap();
        fs::write(root.join("delete.txt"), b"old").unwrap();
        git(root, &["add", "--", "change.bin", "delete.txt"]);
        git(
            root,
            &[
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "user.name=Synthetic",
                "commit",
                "-qm",
                "base",
            ],
        );
        let head = git(root, &["rev-parse", "HEAD"]);
        fs::write(root.join("change.bin"), [0, 4]).unwrap();
        git(root, &["add", "--", "change.bin"]);
        fs::write(root.join("change.bin"), [0, 8]).unwrap();
        fs::remove_file(root.join("delete.txt")).unwrap();
        fs::write(root.join("untracked.bin"), [0, 99]).unwrap();
        let status = git(root, &["status", "--porcelain"]);
        let capture = capture_present_recovery_sources(root, &head, |p| p != "excluded").unwrap();
        assert_eq!(capture.head, head);
        assert_eq!(capture.members.len(), 3);
        let edit = &capture.members["change.bin"];
        assert_eq!(edit.index.as_ref().unwrap().bytes, [0, 4]);
        assert_eq!(edit.worktree.as_ref().unwrap().bytes, [0, 8]);
        assert_eq!(
            capture.members["delete.txt"].index.as_ref().unwrap().bytes,
            b"old"
        );
        assert!(capture.members["delete.txt"].worktree.is_none());
        assert!(capture.members["untracked.bin"].index.is_none());
        assert_eq!(
            capture.members["untracked.bin"]
                .worktree
                .as_ref()
                .unwrap()
                .bytes,
            [0, 99]
        );
        assert_eq!(
            read_present_recovery_source(root, "change.bin", 4).unwrap(),
            Some(vec![0, 8])
        );
        assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
        assert_eq!(git(root, &["status", "--porcelain"]), status);
        assert!(capture_present_recovery_sources(root, &head, |p| p != "change.bin").is_err());
        assert!(capture_present_recovery_sources(root, &"0".repeat(40), |_| true).is_err());
    }
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PresentRecoveryFile {
    bytes: Vec<u8>,
    executable: bool,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PresentRecoveryMember {
    index: Option<PresentRecoveryFile>,
    worktree: Option<PresentRecoveryFile>,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PresentRecoveryCapture {
    head: String,
    members: std::collections::BTreeMap<String, PresentRecoveryMember>,
}

fn capture_present_recovery_sources(
    root: &Path,
    expected_head: &str,
    allowed: impl Fn(&str) -> bool,
) -> Result<PresentRecoveryCapture, ObserverError> {
    const LIMIT: usize = 16 * 1024 * 1024;
    const MAX_MEMBERS: usize = 128;
    const MAX_FILE: usize = 4 * 1024 * 1024;
    let exact_root = std::fs::canonicalize(root).map_err(|e| refusal(root, e.to_string()))?;
    cockpit_git::with_read_only_observation(|| {
        let map_git = |error: cockpit_git::GitError| refusal(&exact_root, error.to_string());
        let git = GitRepository::discover(&exact_root).map_err(map_git)?;
        let topology = git.topology().map_err(map_git)?;
        if topology.worktree_path != exact_root || topology.head.as_deref() != Some(expected_head) {
            return Err(refusal(
                root,
                "recovery source has a different worktree or HEAD",
            ));
        }
        let before = git.source_snapshot_bounded(LIMIT).map_err(map_git)?;
        if before.head.as_deref() != Some(expected_head) {
            return Err(refusal(root, "recovery source HEAD changed"));
        }
        let mut members: std::collections::BTreeMap<_, _> = before
            .changed_paths
            .iter()
            .filter(|path| path.as_str() != ".ai" && !path.starts_with(".ai/"))
            .map(|path| {
                (
                    path.clone(),
                    PresentRecoveryMember {
                        index: None,
                        worktree: None,
                    },
                )
            })
            .collect();
        if members.is_empty()
            || members.len() > MAX_MEMBERS
            || members.keys().any(|path| !allowed(path))
        {
            return Err(refusal(
                root,
                "recovery source set is empty, exceeds its budget or is outside the Contract",
            ));
        }
        let index = git.recovery_index_bounded(LIMIT).map_err(map_git)?;
        if !index.success {
            return Err(refusal(root, "recovery index could not be observed"));
        }
        let mut remaining = LIMIT;
        let mut entries = std::collections::BTreeSet::new();
        for record in index
            .stdout
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty())
        {
            let record = std::str::from_utf8(record)
                .map_err(|_| refusal(root, "recovery index contains a non-UTF-8 record"))?;
            let (descriptor, path) = record
                .split_once('\t')
                .ok_or_else(|| refusal(root, "recovery index record is invalid"))?;
            let Some(member) = members.get_mut(path) else {
                continue;
            };
            let mut fields = descriptor.split_whitespace();
            let (Some(mode @ ("100644" | "100755")), Some(oid), Some("0"), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(refusal(
                    root,
                    "recovery candidate contains a non-regular or unresolved index entry",
                ));
            };
            if !entries.insert(path) {
                return Err(refusal(root, "recovery candidate repeats an index entry"));
            }
            let blob = git
                .blob_bounded(oid, remaining.min(MAX_FILE))
                .map_err(map_git)?;
            if !blob.success || blob.stdout.len() > remaining || blob.stdout.len() > MAX_FILE {
                return Err(refusal(
                    root,
                    "recovery index bytes are unavailable or exceed their budget",
                ));
            }
            remaining -= blob.stdout.len();
            member.index = Some(PresentRecoveryFile {
                bytes: blob.stdout,
                executable: mode == "100755",
            });
        }
        for (path, member) in &mut members {
            member.worktree = read_present_recovery_file(&exact_root, path, remaining as u64)?;
            if let Some(file) = &member.worktree {
                remaining = remaining
                    .checked_sub(file.bytes.len())
                    .ok_or_else(|| refusal(root, "recovery source bytes exceed their budget"))?;
            }
        }
        let after = git.source_snapshot_bounded(LIMIT).map_err(map_git)?;
        let final_index = git.recovery_index_bounded(LIMIT).map_err(map_git)?;
        if before != after || index != final_index || topology != git.topology().map_err(map_git)? {
            return Err(refusal(root, "recovery source changed during capture"));
        }
        for (path, member) in &members {
            if member.worktree != read_present_recovery_file(&exact_root, path, MAX_FILE as u64)? {
                return Err(refusal(
                    root,
                    "recovery source bytes changed during capture",
                ));
            }
        }
        Ok(PresentRecoveryCapture {
            head: expected_head.to_owned(),
            members,
        })
    })
}

#[cfg(test)]
mod recovery_payload_store_tests {
    use super::persist_private_recovery_payload;

    #[test]
    fn recovery_payload_publication_is_immutable_and_replay_safe() {
        let destination = tempfile::tempdir().unwrap();
        let data = b"synthetic private source";
        let first = persist_private_recovery_payload(destination.path(), data).unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), data);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&first).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        assert_eq!(
            persist_private_recovery_payload(destination.path(), data).unwrap(),
            first
        );
        assert_eq!(std::fs::read_dir(destination.path()).unwrap().count(), 1);
        std::fs::write(&first, b"different").unwrap();
        assert!(persist_private_recovery_payload(destination.path(), data).is_err());
        assert_eq!(std::fs::read(&first).unwrap(), b"different");
        assert_eq!(std::fs::read_dir(destination.path()).unwrap().count(), 1);
    }
}

fn persist_private_recovery_payload(
    destination: &Path,
    bytes: &[u8],
) -> Result<std::path::PathBuf, ObserverError> {
    use std::io::{ErrorKind, Write};
    if bytes.is_empty() || bytes.len() > 80 * 1024 * 1024 {
        return Err(refusal(
            destination,
            "recovery payload exceeds its private storage budget",
        ));
    }
    let directory = cap_std::fs::Dir::open_ambient_dir(destination, cap_std::ambient_authority())
        .map_err(|error| refusal(destination, error.to_string()))?;
    let digest = Digest::sha256_bytes(bytes).to_string();
    let name = format!(
        "cockpit-recovery-{}.json",
        digest.trim_start_matches("sha256:")
    );
    let display = destination.join(&name);
    let verify = || -> Result<(), ObserverError> {
        let metadata = directory
            .symlink_metadata(&name)
            .map_err(|error| refusal(&display, error.to_string()))?;
        if !metadata.is_file() {
            return Err(refusal(&display, "recovery payload is not a regular file"));
        }
        #[cfg(unix)]
        {
            use cap_std::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(refusal(
                    &display,
                    "recovery payload does not have private permissions",
                ));
            }
        }
        let retained =
            super::read_cap_file_nofollow_bounded(&directory, &name, &display, bytes.len() as u64)?;
        if retained != bytes {
            return Err(refusal(
                &display,
                "an existing recovery payload has different bytes",
            ));
        }
        Ok(())
    };
    match directory.symlink_metadata(&name) {
        Ok(_) => verify()?,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let mut temporary = tempfile::Builder::new()
                .prefix(".cockpit-recovery-")
                .tempfile_in(destination)
                .map_err(|e| refusal(destination, e.to_string()))?;
            temporary
                .as_file_mut()
                .write_all(bytes)
                .and_then(|()| temporary.as_file().sync_all())
                .map_err(|e| refusal(&display, e.to_string()))?;
            match temporary.persist_noclobber(&display) {
                Ok(_) => verify()?,
                Err(error) if error.error.kind() == ErrorKind::AlreadyExists => verify()?,
                Err(error) => return Err(refusal(&display, error.error.to_string())),
            }
        }
        Err(error) => return Err(refusal(&display, error.to_string())),
    }
    super::evidence_store::sync_cap_directory(&directory, destination)?;
    Ok(display)
}

pub(crate) const PRESERVE_ACTION: &str = "preserve_local_candidate";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PrivateLocalRecoveryPayload<'a> {
    schema_version: u32,
    repository_id: &'a str,
    work_item_id: &'a str,
    contract_digest: &'a Digest,
    checkpoint_digest: &'a Digest,
    source: &'a PresentRecoveryCapture,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum LocalMaterialRecoveryState {
    PreservedOnly,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMaterialRecoveryReceipt {
    schema_version: u32,
    state: LocalMaterialRecoveryState,
    next_step: &'static str,
    work_item_id: String,
    source_head: String,
    source_file_count: usize,
    recovery_digest: Digest,
    historical_ownership_verified: bool,
    material_review_granted: bool,
}

pub fn preserve_local_material_recovery(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> Result<LocalMaterialRecoveryReceipt, ObserverError> {
    super::validate_work_item_id(work_item_id)?;
    let root = std::fs::canonicalize(root).map_err(|error| refusal(root, error.to_string()))?;
    let _lock = super::lifecycle_lock_guard::acquire(&root, work_item_id)?;
    super::require_current_action_admission_with_caller(
        &root,
        work_item_id,
        PRESERVE_ACTION,
        runtime,
        caller,
    )?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let contract = super::read_contract(&contract_path)?;
    let contract_digest = super::contract_digest(&contract_path)?;
    let summary = super::read_json(&summary_path)?;
    if summary["state"].as_str() != Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
        || summary["workItemId"] != work_item_id
        || summary["repositoryId"] != contract.repository_id
        || contract.repository_id != super::repository_id(&root).to_string()
        || summary["checkpointContractDigest"] != contract_digest.to_string()
        || summary["checkpointRepositorySnapshotDigest"]
            != contract.repository_snapshot_digest.to_string()
        || summary["checkpointCount"] != 1
        || summary.get("localCandidateCheckpoint").is_some()
        || super::effective_resource_context(&root, work_item_id, &contract)?.is_some()
    {
        return Err(refusal(
            &root,
            "recovery requires the exact active legacy checkpoint and Contract",
        ));
    }

    let git = GitRepository::discover(&root).map_err(|error| refusal(&root, error.to_string()))?;
    let topology = git
        .topology()
        .map_err(|error| refusal(&root, error.to_string()))?;
    if topology.worktree_path != root
        || topology.kind != cockpit_git::GitTopologyKind::LinkedWorktree
        || topology.branch.is_none()
    {
        return Err(refusal(
            &root,
            "recovery requires the registered linked topic worktree",
        ));
    }
    let capture = capture_present_recovery_sources(&root, &contract.base_revision, |path| {
        super::declared_scope_allows_path(&contract.scope, &contract.out_of_scope, path)
    })?;
    let checkpoint = checkpoint_digest(&root, &summary)?;
    let payload = PrivateLocalRecoveryPayload {
        schema_version: 1,
        repository_id: &contract.repository_id,
        work_item_id,
        contract_digest: &contract_digest,
        checkpoint_digest: &checkpoint,
        source: &capture,
    };
    let bytes = serde_json::to_vec(&payload).map_err(|error| refusal(&root, error.to_string()))?;
    super::require_current_action_admission_with_caller(
        &root,
        work_item_id,
        PRESERVE_ACTION,
        runtime,
        caller,
    )?;
    if !may_preserve_after_capture!(
        super::contract_digest(&contract_path)?,
        contract_digest,
        super::read_json(&summary_path)?,
        summary,
        git.topology()
            .map_err(|error| refusal(&root, error.to_string()))?,
        topology
    ) {
        return Err(refusal(
            &root,
            "recovery authority or worktree changed during capture",
        ));
    }
    persist_private_recovery_payload(&topology.common_dir, &bytes)?;
    Ok(LocalMaterialRecoveryReceipt {
        schema_version: 1,
        state: LocalMaterialRecoveryState::PreservedOnly,
        next_step: "Do not repeat preservation for this same capture. This package is a private copy, does not authorize continuation, and will not be replayed. Keep the original source intact and continue independent work while separate recovery authority is established.",
        work_item_id: work_item_id.into(),
        source_head: capture.head,
        source_file_count: capture.members.len(),
        recovery_digest: Digest::sha256_bytes(&bytes),
        historical_ownership_verified: false,
        material_review_granted: false,
    })
}

#[cfg(test)]
mod advisory_mismatch_tests {
    use super::*;

    #[test]
    fn prepared_candidate_retry_hint_needs_exact_nonadvisory_facts() {
        let digest = Digest::sha256_bytes(b"fixed");
        let requested = LocalMaterialCandidateBinding {
            schema_version: 1,
            repository_id: "repository-fixture".into(),
            work_item_id: "WI-ADVISORY-FIXTURE".into(),
            contract_digest: digest.clone(),
            checkpoint_digest: digest.clone(),
            admission_digest: digest.clone(),
            runtime_digest: digest.clone(),
            git_worktree: "/worktree".into(),
            git_dir: "/git/worktrees/fixture".into(),
            git_common_dir: "/git".into(),
            branch_ref: "refs/heads/fixture".into(),
            parent: "a".repeat(40),
            staged_index_digest: digest,
            staged_paths: vec!["src/lib.rs".into()],
            git_author: "Fixture Author".into(),
            git_committer: "Fixture Committer".into(),
            commit_message: "Exact candidate".into(),
        };
        let mut current = requested.clone();
        current.admission_digest = Digest::sha256_bytes(b"advisory-basis-unavailable");
        let special = |current: &LocalMaterialCandidateBinding, prepared, unavailable| {
            candidate_plan_mismatch_message(current, &requested, prepared, unavailable)
                .contains("retry the same plan")
        };
        assert!(special(&current, true, true));
        let hint = candidate_plan_mismatch_message(&current, &requested, true, true);
        assert!(hint.contains("if the mismatch remains, inspect and refresh"));
        assert!(hint.contains("binding differs while"));
        assert!(!special(&current, false, true));
        assert!(!special(&current, true, false));
        assert!(!special(&requested, true, true));
        current.branch_ref = "refs/heads/changed".into();
        assert!(!special(&current, true, true));
    }
}

mod qualified_rule;
pub(crate) use qualified_rule::freeze_qualified_project_rule;
