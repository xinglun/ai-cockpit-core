use super::{
    ACTIVATION_CONTINUITY_CAPABILITY, ActivationFieldDifference, ActivationOwnerBinding,
    ActivationPublication, ActivationTransitionRecord, BTreeMap, ContinuityCommit, Contract,
    ContractAmendmentReceipt, Digest, ObserverError, Path, PathBuf, PreparedActivationTransition,
    RuntimeContext, Serialize, SummaryState, Value, activation_directory,
    activation_publication_rule, amendment_directory, fs, json, next_activation_publication,
    observed_activation_owner, observed_inputs, read_activation_recovery,
    read_history_with_pending, read_work_item_contract_amendments, record_digest, state_error,
    write_immutable_record,
};

#[derive(Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ActivationWitness {
    schema_version: u32,
    common_identity: [u64; 2],
    owner_git_identity: [u64; 2],
    prepared: PreparedActivationTransition,
}

struct ActivationCustody {
    root: PathBuf,
    git: cockpit_git::GitRepository,
    directory: crate::legacy_closeout_source::PinnedRoot,
    name: String,
    path: PathBuf,
}

impl ActivationCustody {
    fn open(root: &Path, id: &str) -> Result<Self, ObserverError> {
        use crate::legacy_closeout_source::PinnedRoot;
        crate::validate_work_item_id(id)?;
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let git = cockpit_git::GitRepository::discover(&root)
            .map_err(|error| state_error(&root, error.to_string()))?;
        let topology = git
            .topology()
            .map_err(|error| state_error(&root, error.to_string()))?;
        if topology.worktree_path != root {
            return Err(state_error(&root, "activation Git checkout changed"));
        }
        let directory = PinnedRoot::open(&topology.common_dir)?;
        let name = format!("cockpit-activation-{id}.json");
        let path = topology.common_dir.join(&name);
        Ok(Self {
            root,
            git,
            directory,
            name,
            path,
        })
    }

    fn check_owner(
        &self,
        owner: &ActivationOwnerBinding,
    ) -> Result<([u64; 2], [u64; 2]), ObserverError> {
        use crate::legacy_closeout_source::{PinnedRoot, directory_identity};
        self.directory.require_current()?;
        let topology = self
            .git
            .topology()
            .map_err(|error| state_error(&self.path, error.to_string()))?;
        if topology.worktree_path != self.root
            || observed_activation_owner(&self.root)? != *owner
            || topology.common_dir.join(&self.name) != self.path
        {
            return Err(state_error(
                &self.path,
                "activation witness belongs to another Git checkout",
            ));
        }
        let expected_branch = format!("refs/heads/{}", owner.branch);
        let registered = crate::git_worktree_records(&self.root)?
            .into_iter()
            .filter(|entry| {
                entry.head == topology.head
                    && entry.branch_ref.as_deref() == Some(expected_branch.as_str())
                    && entry
                        .path
                        .as_ref()
                        .and_then(|path| path.canonicalize().ok())
                        .as_ref()
                        == Some(&self.root)
            })
            .count();
        if registered != 1 {
            return Err(state_error(
                &self.path,
                "activation requires one exact registered Git checkout",
            ));
        }
        let owner_dir = PinnedRoot::open(&topology.git_dir)?;
        let ids = (
            directory_identity(&topology.common_dir, &self.directory.directory()?)?,
            directory_identity(&topology.git_dir, &owner_dir.directory()?)?,
        );
        owner_dir.require_current()?;
        self.directory.require_current()?;
        Ok(ids)
    }

    fn verify(&self, record: &ActivationWitness) -> Result<(), ObserverError> {
        if record.schema_version != 1
            || self.name
                != format!(
                    "cockpit-activation-{}.json",
                    record.prepared.record.work_item_id
                )
            || self.check_owner(&record.prepared.record.owner)?
                != (record.common_identity, record.owner_git_identity)
            || record.prepared.record_digest != record_digest(&record.prepared.record, &self.path)?
        {
            return Err(state_error(
                &self.path,
                "invalid native activation custody binding",
            ));
        }
        Ok(())
    }

    fn read(&self) -> Result<Option<(Vec<u8>, ActivationWitness)>, ObserverError> {
        let dir = self.directory.directory()?;
        let bytes = match crate::legacy_closeout_source::read_regular_cap_bounded(
            &dir,
            &self.name,
            &self.path,
            4 * 1024 * 1024,
        ) {
            Ok(bytes) => bytes,
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                self.directory.require_current()?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let record = serde_json::from_value(crate::parse_governance_json(&self.path, &bytes)?)
            .map_err(|error| state_error(&self.path, error.to_string()))?;
        self.verify(&record)?;
        self.directory.require_current()?;
        Ok(Some((bytes, record)))
    }

    fn publish(&self, prepared: &PreparedActivationTransition) -> Result<(), ObserverError> {
        let (common_identity, owner_git_identity) = self.check_owner(&prepared.record.owner)?;
        let record = ActivationWitness {
            schema_version: 1,
            common_identity,
            owner_git_identity,
            prepared: prepared.clone(),
        };
        self.verify(&record)?;
        let bytes = activation_bytes(&record, &self.path)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(state_error(
                &self.path,
                "activation custody record exceeds bounded size",
            ));
        }
        crate::evidence_store::write_cap_immutable(
            &self.directory.directory()?,
            &self.name,
            &self.path,
            &bytes,
        )?;
        self.directory.require_current()?;
        Ok(())
    }
}

fn activation_bytes<T: Serialize>(value: &T, path: &Path) -> Result<Vec<u8>, ObserverError> {
    serde_json::to_vec_pretty(value).map_err(|error| state_error(path, error.to_string()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActivationSide {
    Before,
    After,
    Other,
}

fn activation_side(current: &[u8], before: &[u8], after: &[u8]) -> ActivationSide {
    if current == before {
        ActivationSide::Before
    } else if current == after {
        ActivationSide::After
    } else {
        ActivationSide::Other
    }
}

pub(super) fn activation_differences(
    before: &Value,
    after: &Value,
    legacy_csv: bool,
) -> Result<Vec<ActivationFieldDifference>, ObserverError> {
    let invalid = || {
        state_error(
            "activation-transition",
            "unexplained activation Contract change",
        )
    };
    if before["state"].as_str() != Some(SummaryState::NotReady.as_str())
        || after["state"].as_str() != Some(SummaryState::ImplementationActive.as_str())
    {
        return Err(invalid());
    }
    let a = before.as_object().ok_or_else(invalid)?;
    let b = after.as_object().ok_or_else(invalid)?;
    if a.keys().ne(b.keys()) {
        return Err(invalid());
    }
    let mut differences = Vec::new();
    for (key, old) in a {
        let new = &b[key];
        if old == new {
            continue;
        }
        let permitted = matches!(
            key.as_str(),
            "state" | "baseRevision" | "repositorySnapshotDigest"
        ) || (legacy_csv
            && key == "outOfScope"
            && old.as_array().is_some_and(|values| {
                let mut split = Vec::new();
                for value in values {
                    let Some(value) = value.as_str() else {
                        return false;
                    };
                    for part in value.split(',') {
                        if part.is_empty() {
                            return false;
                        }
                        split.push(Value::String(part.into()));
                    }
                }
                *new == Value::Array(split)
            }));
        if !permitted {
            return Err(state_error(
                "activation-transition",
                format!("unexplained activation Contract change at /{key}; amend the plan first"),
            ));
        }
        differences.push(ActivationFieldDifference {
            path: format!("/{key}"),
            old_value: old.clone(),
            new_value: new.clone(),
        });
    }
    Ok(differences)
}

fn activation_input_digest(contract: &Value) -> Result<Digest, ObserverError> {
    let fields = [
        "intent",
        "goal",
        "scope",
        "outOfScope",
        "risk",
        "authority",
        "acceptanceCriteria",
        "requiredEvidenceClasses",
        "verification",
    ];
    let input = fields
        .into_iter()
        .map(|key| (key.to_owned(), contract[key].clone()))
        .collect::<BTreeMap<_, _>>();
    record_digest(&input, Path::new("activation-input"))
}

pub(super) fn continuity_record_directory(path: &Path) -> Result<bool, ObserverError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(ObserverError::Read {
                path: path.into(),
                source,
            });
        }
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(state_error(
            path,
            "continuity evidence directory must be regular",
        ));
    }
    for entry in fs::read_dir(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })? {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?;
        if !matches!(
            entry.file_name().to_str(),
            Some("prepared.json" | "committed.json")
        ) || !crate::is_regular_non_symlink(&entry.path())?
        {
            return Err(state_error(
                path,
                "unexpected or non-regular continuity evidence",
            ));
        }
    }
    Ok(true)
}

fn read_activation_transition(
    root: &Path,
    id: &str,
) -> Result<Option<PreparedActivationTransition>, ObserverError> {
    let directory = activation_directory(root, id);
    if !continuity_record_directory(&directory)? {
        return Ok(None);
    }
    let prepared_path = directory.join("prepared.json");
    let committed_path = directory.join("committed.json");
    let prepared_exists = prepared_path
        .try_exists()
        .map_err(|source| ObserverError::Read {
            path: prepared_path.clone(),
            source,
        })?;
    let committed_exists = committed_path
        .try_exists()
        .map_err(|source| ObserverError::Read {
            path: committed_path.clone(),
            source,
        })?;
    if !prepared_exists && !committed_exists {
        return Ok(None);
    }
    if !prepared_exists || !committed_exists {
        return Err(state_error(
            directory,
            "unresolved activation transition transaction",
        ));
    }
    let git = cockpit_git::GitRepository::discover(root)
        .map_err(|error| state_error(&directory, error.to_string()))?;
    let topology = git
        .topology()
        .map_err(|error| state_error(&directory, error.to_string()))?;
    let head = topology
        .head
        .ok_or_else(|| state_error(&directory, "activation history requires a committed HEAD"))?;
    let local_owner = topology
        .branch
        .as_ref()
        .map(|branch| ActivationOwnerBinding {
            worktree_path: topology.repository_root.to_string_lossy().into_owned(),
            common_directory_id: Digest::sha256_bytes(
                topology.common_dir.to_string_lossy().as_bytes(),
            ),
            branch: branch.clone(),
        });
    let prepared_current_bytes =
        fs::read(&prepared_path).map_err(|source| ObserverError::Read {
            path: prepared_path.clone(),
            source,
        })?;
    let committed_current_bytes =
        fs::read(&committed_path).map_err(|source| ObserverError::Read {
            path: committed_path.clone(),
            source,
        })?;
    let candidate: PreparedActivationTransition =
        serde_json::from_slice(&prepared_current_bytes)
            .map_err(|error| state_error(&prepared_path, error.to_string()))?;
    let local_owner_matches = local_owner.as_ref() == Some(&candidate.record.owner);
    let prepared_anchor = activation_path_history_anchor(
        &git,
        &head,
        &prepared_path,
        &format!(".ai/evidence/{id}.activation-transition/prepared.json"),
        &prepared_current_bytes,
    )?;
    let committed_anchor = activation_path_history_anchor(
        &git,
        &head,
        &committed_path,
        &format!(".ai/evidence/{id}.activation-transition/committed.json"),
        &committed_current_bytes,
    )?;
    let both_committed = prepared_anchor == ActivationPathHistoryAnchor::Committed
        && committed_anchor == ActivationPathHistoryAnchor::Committed;
    let pending_for_exact_owner = local_owner_matches
        && prepared_anchor == ActivationPathHistoryAnchor::NotIntroduced
        && committed_anchor == ActivationPathHistoryAnchor::NotIntroduced;
    if !both_committed && !pending_for_exact_owner {
        return Err(state_error(
            directory,
            "activation transaction has no committed introduction for this checkout unless both records are still new to their exact owner",
        ));
    }
    let prepared: PreparedActivationTransition = serde_json::from_slice(&prepared_current_bytes)
        .map_err(|error| state_error(&prepared_path, error.to_string()))?;
    let committed: ContinuityCommit = serde_json::from_slice(&committed_current_bytes)
        .map_err(|error| state_error(&committed_path, error.to_string()))?;
    let record = &prepared.record;
    let expected_start = json!({
        "eventType":"work_item_started", "occurredAt":record.recorded_at,
        "recordedAt":record.recorded_at, "actorProvenance":"unknown",
        "runtimeVersion":record.runtime.runtime_version,
        "runtimeDigest":record.runtime.runtime_digest,
    });
    if prepared.record_digest != record_digest(record, &prepared_path)?
        || committed.schema_version != 1
        || committed.prepared_digest != prepared.record_digest
        || chrono::DateTime::parse_from_rfc3339(&committed.recorded_at).is_err()
        || record.schema_version != 1
        || record.capability != ACTIVATION_CONTINUITY_CAPABILITY
        || record.repository_id != crate::repository_id(root).to_string()
        || record.work_item_id != id
        || record.runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION
        || record.runtime.runtime_version.trim().is_empty()
        || !crate::valid_git_object_id(&record.observed_head)
        || record.previous_contract["repositoryId"] != json!(record.repository_id)
        || record.new_contract["repositoryId"] != json!(record.repository_id)
        || record.previous_contract["workItemId"] != id
        || record.new_contract["workItemId"] != id
        || record.previous_contract_digest
            != record_digest(&record.previous_contract, &prepared_path)?
        || record.new_contract_digest != record_digest(&record.new_contract, &prepared_path)?
        || record.previous_summary_digest
            != record_digest(&record.previous_summary, &prepared_path)?
        || record.new_summary_digest != record_digest(&record.new_summary, &prepared_path)?
        || record.previous_summary["state"].as_str() != Some(SummaryState::NotReady.as_str())
        || record.previous_summary["checkpointCount"] != json!(0)
        || record.previous_summary["repositoryId"] != json!(record.repository_id)
        || record.previous_summary["workItemId"] != id
        || record.new_summary["state"].as_str() != Some(SummaryState::ImplementationActive.as_str())
        || record.new_summary["checkpointCount"] != json!(0)
        || record.new_summary["repositoryId"] != json!(record.repository_id)
        || record.new_summary["workItemId"] != id
        || record.new_summary["lifecycleFacts"]["start"] != record.start_fact
        || record.new_contract["repositorySnapshotDigest"]
            != json!(record.repository_snapshot_digest)
        || record.new_contract["baseRevision"] != record.observed_base_revision
        || record.differences
            != activation_differences(&record.previous_contract, &record.new_contract, false)?
        || record.input_digest != activation_input_digest(&record.new_contract)?
        || record.start_fact != expected_start
        || chrono::DateTime::parse_from_rfc3339(&record.recorded_at).is_err()
    {
        return Err(state_error(
            directory,
            "activation transition binding or digest is invalid",
        ));
    }
    Ok(Some(prepared))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActivationPathHistoryAnchor {
    Committed,
    NotIntroduced,
}

#[cfg(test)]
thread_local! {
    pub(super) static ACTIVATION_HISTORY_FAILURE: std::cell::RefCell<Option<cockpit_git::GitError>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) fn activation_path_history_anchor(
    git: &cockpit_git::GitRepository,
    head: &str,
    path: &Path,
    literal_repo_path: &str,
    current_bytes: &[u8],
) -> Result<ActivationPathHistoryAnchor, ObserverError> {
    #[cfg(test)]
    let introduction = match ACTIVATION_HISTORY_FAILURE.with_borrow_mut(Option::take) {
        Some(error) => Err(error),
        None => git.first_path_introduction_bounded(head, literal_repo_path),
    };
    #[cfg(not(test))]
    let introduction = git.first_path_introduction_bounded(head, literal_repo_path);
    match introduction {
        Ok(introduction) if introduction.bytes == current_bytes => {
            Ok(ActivationPathHistoryAnchor::Committed)
        }
        Ok(_) => Err(state_error(
            path,
            "activation record bytes differ from their first committed introduction",
        )),
        Err(cockpit_git::GitError::PathNotIntroduced(_)) => {
            Ok(ActivationPathHistoryAnchor::NotIntroduced)
        }
        Err(error) => Err(state_error(
            path,
            format!("cannot prove committed activation history: {error}"),
        )),
    }
}

pub(crate) fn validate_transition_chain(
    root: &Path,
    id: &str,
    history: &[ContractAmendmentReceipt],
    candidate_previous: Option<&Digest>,
) -> Result<(), ObserverError> {
    let transition = read_activation_transition(root, id)?;
    let recovery = read_activation_recovery(root, id, history)?;
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    if let Ok(summary) = crate::read_json(&summary_path)
        && ((!summary["activationContinuity"].is_null() && transition.is_none())
            || (!summary["activationRecovery"].is_null() && recovery.is_none()))
    {
        return Err(state_error(
            summary_path,
            "orphan continuity Summary marker has no committed native evidence",
        ));
    }
    if transition.is_some() && recovery.is_some() {
        return Err(state_error(
            root,
            "forward proof and legacy recovery cannot explain the same activation",
        ));
    }
    let mut previous: Option<&ContractAmendmentReceipt> = None;
    for (index, next_previous) in history
        .iter()
        .map(|receipt| &receipt.previous_contract_digest)
        .chain(candidate_previous)
        .enumerate()
    {
        if let Some(tail) = previous
            && &tail.new_contract_digest != next_previous
        {
            let valid = transition.as_ref().is_some_and(|prepared| {
                let proof = &prepared.record;
                !tail.checkpointed
                    && proof.journal_sequence == tail.sequence
                    && proof.journal_digest == tail.journal_digest
                    && proof.previous_contract_digest == tail.new_contract_digest
                    && &proof.new_contract_digest == next_previous
            }) || recovery.as_ref().is_some_and(|record| {
                let request = &record.request;
                !tail.checkpointed
                    && request.boundary_journal_digest == tail.journal_digest
                    && request.before_activation_contract_digest == tail.new_contract_digest
                    && &request.after_activation_contract_digest == next_previous
            });
            if !valid {
                return Err(state_error(
                    amendment_directory(root, id),
                    "amendment Contract transition chain is discontinuous",
                ));
            }
        }
        previous = history.get(index);
    }
    Ok(())
}

pub(crate) fn prepare_activation_transition(
    root: &Path,
    id: &str,
    before: &Value,
    after: &Value,
    previous_summary: &Value,
    new_summary: &Value,
    runtime: Option<&RuntimeContext>,
) -> Result<Option<(PreparedActivationTransition, bool)>, ObserverError> {
    let (history, pending) = read_history_with_pending(root, id)?;
    if pending.is_some() {
        return Err(state_error(
            root,
            "activation cannot finish a pending amendment",
        ));
    }
    validate_transition_chain(root, id, &history, None)?;
    let Some(tail) = history.last() else {
        return Ok(None);
    };
    let runtime =
        runtime.ok_or_else(|| state_error(root, "activation proof requires Runtime identity"))?;
    if runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION
        || runtime.runtime_version.trim().is_empty()
        || runtime.runtime_version == "0.2.105"
        || previous_summary["checkpointCount"] != json!(0)
        || previous_summary["state"].as_str() != Some(SummaryState::NotReady.as_str())
        || previous_summary["repositoryId"] != crate::repository_id(root).to_string()
        || previous_summary["workItemId"] != id
        || new_summary["checkpointCount"] != json!(0)
        || new_summary["state"].as_str() != Some(SummaryState::ImplementationActive.as_str())
        || tail.checkpointed
        || record_digest(before, root)? != tail.new_contract_digest
    {
        return Err(state_error(
            root,
            "activation requires an exact uncheckpointed journal baseline",
        ));
    }
    let directory = activation_directory(root, id);
    if continuity_record_directory(&directory)?
        && (directory.join("prepared.json").exists() || directory.join("committed.json").exists())
    {
        return Err(state_error(
            directory,
            "activation transition already exists or is pending",
        ));
    }
    let typed: Contract = serde_json::from_value(after.clone())
        .map_err(|error| state_error(root, error.to_string()))?;
    typed
        .validate()
        .map_err(|errors| state_error(root, errors.join("; ")))?;
    if after["repositorySnapshotDigest"] != json!(observed_inputs(root)?.0) {
        return Err(state_error(
            root,
            "activation snapshot changed before preparation",
        ));
    }
    let record = ActivationTransitionRecord {
        schema_version: 1,
        capability: ACTIVATION_CONTINUITY_CAPABILITY.into(),
        repository_id: crate::repository_id(root).to_string(),
        work_item_id: id.into(),
        owner: observed_activation_owner(root)?,
        runtime: runtime.clone(),
        observed_head: cockpit_git::GitRepository::discover(root)
            .and_then(|git| git.topology())
            .map_err(|error| state_error(root, error.to_string()))?
            .head
            .ok_or_else(|| state_error(root, "activation head is missing"))?,
        journal_sequence: tail.sequence,
        journal_digest: tail.journal_digest.clone(),
        previous_contract: before.clone(),
        new_contract: after.clone(),
        previous_contract_digest: record_digest(before, root)?,
        new_contract_digest: record_digest(after, root)?,
        previous_summary_digest: record_digest(previous_summary, root)?,
        new_summary_digest: record_digest(new_summary, root)?,
        previous_summary: previous_summary.clone(),
        new_summary: new_summary.clone(),
        repository_snapshot_digest: after["repositorySnapshotDigest"]
            .as_str()
            .ok_or_else(|| state_error(root, "activation snapshot is missing"))?
            .parse::<Digest>()
            .map_err(|error| state_error(root, error.to_string()))?,
        observed_base_revision: after["baseRevision"]
            .as_str()
            .ok_or_else(|| state_error(root, "activation base is missing"))?
            .into(),
        input_digest: activation_input_digest(after)?,
        differences: activation_differences(before, after, false)?,
        start_fact: new_summary["lifecycleFacts"]["start"].clone(),
        recorded_at: new_summary["lifecycleFacts"]["start"]["recordedAt"]
            .as_str()
            .ok_or_else(|| state_error(root, "activation start fact is missing"))?
            .into(),
    };
    let prepared = PreparedActivationTransition {
        record_digest: record_digest(&record, root)?,
        record,
    };
    let custodied = before["authority"] == "authorized"
        && typed
            .task_authorization_policy()
            .map_err(|error| state_error(root, error))?
            .is_none()
        && crate::lifecycle::exact_native_activation_scaffold_origin(root, &typed)?;
    if custodied {
        ActivationCustody::open(root, id)?.publish(&prepared)?;
        let (parent, _, display) = open_activation_mirror(root, id)?;
        crate::evidence_store::write_cap_immutable(
            &parent,
            "prepared.json",
            &display,
            &activation_bytes(&prepared, &display)?,
        )?;
    } else {
        write_immutable_record(&directory.join("prepared.json"), &prepared)?;
    }
    Ok(Some((prepared, custodied)))
}

fn open_activation_mirror(
    root: &Path,
    id: &str,
) -> Result<(cap_std::fs::Dir, String, PathBuf), ObserverError> {
    let worktree = crate::legacy_closeout_source::PinnedRoot::open(root)?;
    let ai = crate::open_cap_directory_nofollow_strict(
        &worktree.directory()?,
        ".ai",
        &root.join(".ai"),
    )?;
    let evidence =
        crate::open_cap_directory_nofollow_strict(&ai, "evidence", &root.join(".ai/evidence"))?;
    let leaf = format!("{id}.activation-transition");
    let display = root.join(format!(".ai/evidence/{leaf}/prepared.json"));
    let directory =
        crate::create_and_open_cap_directory(&evidence, &leaf, &activation_directory(root, id))?;
    worktree.require_current()?;
    Ok((
        directory,
        format!(".ai/evidence/{leaf}/prepared.json"),
        display,
    ))
}

pub(crate) fn resume_custodied_activation(
    root: &Path,
    id: &str,
    runtime: &RuntimeContext,
    project: impl FnOnce(
        &Path,
        &ActivationTransitionRecord,
        Option<&str>,
    ) -> Result<(Value, Value), ObserverError>,
) -> Result<Option<String>, ObserverError> {
    let custody = ActivationCustody::open(root, id)?;
    let Some((witness_bytes, witness)) = custody.read()? else {
        return Ok(None);
    };
    let root = &custody.root;
    let lock = crate::acquire_lifecycle_lock(root, id)?;
    let hold = |message: &str| {
        state_error(
            &custody.path,
            format!("custodied activation held: {message}"),
        )
    };
    let prepared = &witness.prepared;
    let record = &prepared.record;
    let directory = activation_directory(root, id);
    let prepared_relative = format!(".ai/evidence/{id}.activation-transition/prepared.json");
    let committed_relative = format!(".ai/evidence/{id}.activation-transition/committed.json");
    let contract_relative = format!(".ai/work-items/active/{id}.contract.json");
    let summary_relative = format!(".ai/work-items/active/{id}.summary.json");
    let read = |relative: &str| {
        crate::registered_worktree_evidence::read_registered_worktree_file_bounded(
            root,
            relative,
            4 * 1024 * 1024,
        )
        .map_err(|message| state_error(root.join(relative), message))
    };
    let optional = |relative: &str| match root.join(relative).symlink_metadata() {
        Ok(_) => read(relative).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ObserverError::Read {
            path: root.join(relative),
            source,
        }),
    };
    let expected_mirror = activation_bytes(prepared, &custody.path)?;
    let read_mirror = || -> Result<bool, ObserverError> {
        let _ = continuity_record_directory(&directory)?;
        match optional(&prepared_relative)? {
            None => Ok(false),
            Some(bytes) if bytes == expected_mirror => Ok(true),
            Some(_) => Err(hold("editable mirror differs from native custody")),
        }
    };
    let require_witness = || -> Result<(), ObserverError> {
        lock.require_subject(root, id)?;
        if custody
            .read()?
            .as_ref()
            .is_none_or(|(bytes, _)| *bytes != witness_bytes)
        {
            return Err(hold("native custody changed"));
        }
        Ok(())
    };
    require_witness()?;
    let initial_mirror = read_mirror()?;
    if let Some(marker) = optional(&committed_relative)? {
        let marker: ContinuityCommit = serde_json::from_value(crate::parse_governance_json(
            &root.join(&committed_relative),
            &marker,
        )?)
        .map_err(|error| hold(&error.to_string()))?;
        let active_summary =
            crate::parse_governance_json(&root.join(&summary_relative), &read(&summary_relative)?)?;
        let active_contract = crate::parse_governance_json(
            &root.join(&contract_relative),
            &read(&contract_relative)?,
        )?;
        if !initial_mirror
            || marker.schema_version != 1
            || marker.prepared_digest != prepared.record_digest
            || chrono::DateTime::parse_from_rfc3339(&marker.recorded_at).is_err()
            || active_summary["lifecycleFacts"]["start"] != record.start_fact
            || active_summary["workItemId"] != id
            || active_summary["repositoryId"] != record.repository_id
            || active_summary["state"].as_str() == Some(SummaryState::NotReady.as_str())
            || active_contract["workItemId"] != id
            || active_contract["repositoryId"] != record.repository_id
            || active_contract["state"] == "not_ready"
        {
            return Err(hold(
                "completion marker does not bind an observed activated Work Item",
            ));
        }
        return Ok(None);
    }

    let prior: Contract = serde_json::from_value(record.previous_contract.clone())
        .map_err(|error| hold(&error.to_string()))?;
    let history = read_work_item_contract_amendments(root, id)?;
    let tail = history
        .last()
        .ok_or_else(|| hold("no committed amendment"))?;
    if record.schema_version != 1
        || record.capability != ACTIVATION_CONTINUITY_CAPABILITY
        || record.repository_id != crate::repository_id(root).to_string()
        || record.work_item_id != id
        || &record.runtime != runtime
        || runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION
        || record.previous_contract["authority"] != "authorized"
        || prior
            .task_authorization_policy()
            .map_err(|error| hold(&error))?
            .is_some()
        || record.previous_contract_digest
            != record_digest(&record.previous_contract, &custody.path)?
        || record.new_contract_digest != record_digest(&record.new_contract, &custody.path)?
        || record.previous_summary_digest != record_digest(&record.previous_summary, &custody.path)?
        || record.new_summary_digest != record_digest(&record.new_summary, &custody.path)?
        || record.journal_sequence != tail.sequence
        || record.journal_digest != tail.journal_digest
        || record.previous_contract_digest != tail.new_contract_digest
        || history.iter().any(|entry| entry.checkpointed)
        || history
            .windows(2)
            .any(|pair| pair[0].new_contract_digest != pair[1].previous_contract_digest)
        || record.previous_summary["state"].as_str() != Some(SummaryState::NotReady.as_str())
        || record.previous_summary["checkpointCount"] != json!(0)
        || record.previous_summary["repositoryId"] != record.repository_id
        || record.previous_summary["workItemId"] != id
        || record.differences
            != activation_differences(&record.previous_contract, &record.new_contract, false)?
        || record.input_digest != activation_input_digest(&record.new_contract)?
        || record.start_fact != record.new_summary["lifecycleFacts"]["start"]
        || record.recorded_at != record.start_fact["recordedAt"]
        || chrono::DateTime::parse_from_rfc3339(&record.recorded_at).is_err()
        || !crate::lifecycle::exact_native_activation_scaffold_origin(root, &prior)?
    {
        return Err(hold(
            "original declaration, authority, Runtime or amendment changed",
        ));
    }
    let require_source = || -> Result<(), ObserverError> {
        if observed_activation_owner(root)? != record.owner
            || custody
                .git
                .topology()
                .map_err(|error| hold(&error.to_string()))?
                .head
                .as_deref()
                != Some(record.observed_head.as_str())
            || observed_inputs(root)?.0 != record.repository_snapshot_digest
            || read_work_item_contract_amendments(root, id)? != history
        {
            return Err(hold("worktree, source, or amendment changed"));
        }
        Ok(())
    };
    require_source()?;
    let (new_contract, new_summary) = project(
        root,
        record,
        initial_mirror.then_some(prepared_relative.as_str()),
    )?;
    if new_contract != record.new_contract || new_summary != record.new_summary {
        return Err(hold(
            "native re-projection differs from the sealed activation",
        ));
    }
    let old_contract = activation_bytes(&record.previous_contract, &custody.path)?;
    let old_summary = activation_bytes(&record.previous_summary, &custody.path)?;
    let new_contract = activation_bytes(&new_contract, &custody.path)?;
    let new_summary = activation_bytes(&new_summary, &custody.path)?;
    crate::evidence_store::sync_cap_directory(&custody.directory.directory()?, &custody.path)?;
    let active =
        crate::legacy_closeout_source::PinnedRoot::open(&root.join(".ai/work-items/active"))?;
    for _ in 0..4 {
        require_witness()?;
        let source = require_source().and_then(|_| active.require_current());
        let marker_present = source.is_ok() && optional(&committed_relative)?.is_some();
        if !activation_publication_rule::activation_reentry_window_open!(
            source.is_ok(),
            marker_present
        ) {
            source?;
            return Err(hold("completion marker appeared during native re-entry"));
        }
        let step = next_activation_publication(
            read_mirror()?,
            activation_side(&read(&contract_relative)?, &old_contract, &new_contract),
            activation_side(&read(&summary_relative)?, &old_summary, &new_summary),
        )
        .ok_or_else(|| hold("active pair is not an exact ordered activation prefix"))?;
        let write_member = |suffix: &str, bytes: &[u8], relative: &str| {
            crate::evidence_store::atomic_replace_cap_strict(
                &active.directory()?,
                &format!("{id}.{suffix}.json"),
                &root.join(relative),
                bytes,
            )
        };
        match step {
            ActivationPublication::Mirror => {
                let (parent, _, display) = open_activation_mirror(root, id)?;
                crate::evidence_store::write_cap_immutable(
                    &parent,
                    "prepared.json",
                    &display,
                    &expected_mirror,
                )?;
            }
            ActivationPublication::Contract => {
                write_member("contract", &new_contract, &contract_relative)?
            }
            ActivationPublication::Summary => {
                write_member("summary", &new_summary, &summary_relative)?
            }
            ActivationPublication::Marker => {
                commit_custodied_activation(root, id, prepared)?;
                return Ok(Some(record.recorded_at.clone()));
            }
        }
    }
    Err(hold("activation did not reach its terminal publication"))
}

pub(crate) fn commit_activation_transition(
    root: &Path,
    id: &str,
    prepared: &PreparedActivationTransition,
) -> Result<(), ObserverError> {
    commit_activation_record(root, id, prepared, false)
}

pub(crate) fn commit_custodied_activation(
    root: &Path,
    id: &str,
    prepared: &PreparedActivationTransition,
) -> Result<(), ObserverError> {
    commit_activation_record(root, id, prepared, true)
}

fn commit_activation_record(
    root: &Path,
    id: &str,
    prepared: &PreparedActivationTransition,
    custodied: bool,
) -> Result<(), ObserverError> {
    let record = &prepared.record;
    let contract =
        crate::read_json(&root.join(format!(".ai/work-items/active/{id}.contract.json")))?;
    let summary = crate::read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json")))?;
    let history = read_work_item_contract_amendments(root, id)?;
    if record.owner != observed_activation_owner(root)?
        || cockpit_git::GitRepository::discover(root)
            .and_then(|git| git.topology())
            .map_err(|error| state_error(root, error.to_string()))?
            .head
            .as_deref()
            != Some(record.observed_head.as_str())
        || observed_inputs(root)?.0 != record.repository_snapshot_digest
        || record_digest(&contract, root)? != record.new_contract_digest
        || record_digest(&summary, root)? != record.new_summary_digest
        || history.last().is_none_or(|tail| {
            tail.sequence != record.journal_sequence || tail.journal_digest != record.journal_digest
        })
    {
        return Err(state_error(
            root,
            "activation changed before its commit marker",
        ));
    }
    let marker = ContinuityCommit {
        schema_version: 1,
        prepared_digest: prepared.record_digest.clone(),
        recorded_at: crate::usage::lifecycle_now(),
    };
    if custodied {
        let (parent, _, display) = open_activation_mirror(root, id)?;
        let path = display.with_file_name("committed.json");
        crate::evidence_store::write_cap_immutable(
            &parent,
            "committed.json",
            &path,
            &activation_bytes(&marker, &path)?,
        )?;
        Ok(())
    } else {
        write_immutable_record(
            &activation_directory(root, id).join("committed.json"),
            &marker,
        )
    }
}
