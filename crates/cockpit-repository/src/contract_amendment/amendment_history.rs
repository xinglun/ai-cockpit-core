use super::{
    ActivationPathHistoryAnchor, BTreeMap, CommittedRecord, Contract, ContractAmendmentReceipt,
    DelegatedDevelopmentReview, Digest, ObserverError, Path, PreparedRecord,
    ValidatedAmendmentPredecessor, Value, ZERO_JOURNAL_DIGEST_SEED, activation_path_history_anchor,
    amendment_directory, amendment_error_message, amendment_record_path,
    apply_runtime_capability_requirements, apply_typed_amendment, changed_values, fs, json,
    observed_activation_owner, policy_review_requirements, record_digest,
    resource_transition_apply_resource, resource_transition_resource_request,
    resource_transition_valid_unreviewed_checkpoint, resource_transition_validate_owner,
    resource_transition_verify_preflight_proof, state_error, validate_delegated_review,
    validate_transition_chain,
};

pub(super) fn journal_digest(receipt: &ContractAmendmentReceipt) -> Result<Digest, ObserverError> {
    let mut core = serde_json::to_value(receipt)
        .map_err(|error| state_error("contract-amendment-journal", error.to_string()))?;
    core.as_object_mut()
        .expect("receipt serializes as an object")
        .remove("journalDigest");
    record_digest(
        &json!({
            "previousJournalDigest": receipt.previous_journal_digest,
            "receipt": core,
        }),
        Path::new("contract-amendment-journal"),
    )
}

pub(super) fn load_history(
    root: &Path,
    work_item_id: &str,
    allow_pending: bool,
) -> Result<(Vec<ContractAmendmentReceipt>, Option<PreparedRecord>), ObserverError> {
    let (history, pending, _) =
        load_history_with_predecessor(root, work_item_id, allow_pending, None)?;
    Ok((history, pending))
}

type HistoryWithPredecessor = (
    Vec<ContractAmendmentReceipt>,
    Option<PreparedRecord>,
    Option<PredecessorCandidate>,
);

pub(super) struct PredecessorCandidate {
    pub(super) contract: Value,
    checkpointed_verification: bool,
}

fn require_file(path: &Path, is_file: bool) -> Result<(), ObserverError> {
    if !is_file {
        return Err(state_error(
            path,
            "amendment history contains a non-file entry",
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn scan_io<T>(path: &Path, result: std::io::Result<T>) -> Result<T, ObserverError> {
    result.map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })
}

#[cfg(unix)]
fn finish_scan(
    result: Result<(), ObserverError>,
    identity: Result<(), ObserverError>,
) -> Result<(), ObserverError> {
    identity?;
    result
}

#[cfg(unix)]
fn scan_held(
    directory: &Path,
    held: &cap_std::fs::Dir,
    confirm: impl Fn() -> Result<(), ObserverError>,
    mut visit: impl FnMut(std::ffi::OsString, std::path::PathBuf, bool) -> Result<(), ObserverError>,
) -> Result<(), ObserverError> {
    confirm()?;
    let result = (|| {
        for entry in scan_io(directory, held.entries())? {
            let name = scan_io(directory, entry)?.file_name();
            let path = directory.join(&name);
            let metadata = scan_io(&path, held.symlink_metadata(&name))?;
            visit(name, path, metadata.file_type().is_file())?;
        }
        Ok(())
    })();
    finish_scan(result, confirm())
}

fn journal_chain(
    root: &Path,
    root_dir: &cap_std::fs::Dir,
    work_item_id: &str,
    directory: &Path,
) -> Result<[cap_std::fs::Dir; 3], ObserverError> {
    let ai = crate::open_cap_directory_nofollow_strict(root_dir, ".ai", &root.join(".ai"))?;
    let evidence =
        crate::open_cap_directory_nofollow_strict(&ai, "evidence", &root.join(".ai/evidence"))?;
    let journal = crate::open_cap_directory_nofollow_strict(
        &evidence,
        &format!("{work_item_id}.contract-amendments"),
        directory,
    )?;
    Ok([ai, evidence, journal])
}

#[cfg(unix)]
fn confirm_chain(
    root: &Path,
    root_dir: &cap_std::fs::Dir,
    work_item_id: &str,
    directory: &Path,
    held: &[cap_std::fs::Dir; 3],
) -> Result<(), ObserverError> {
    use crate::legacy_closeout_source::directory_identity;
    let current = journal_chain(root, root_dir, work_item_id, directory)?;
    let paths = [
        root.join(".ai"),
        root.join(".ai/evidence"),
        directory.to_owned(),
    ];
    for ((before, now), path) in held.iter().zip(&current).zip(paths) {
        if directory_identity(&path, before)? != directory_identity(&path, now)? {
            return Err(state_error(
                &path,
                "amendment history directory identity changed",
            ));
        }
    }
    Ok(())
}

pub(super) fn load_history_with_predecessor(
    root: &Path,
    work_item_id: &str,
    allow_pending: bool,
    predecessor: Option<&Digest>,
) -> Result<HistoryWithPredecessor, ObserverError> {
    let directory = amendment_directory(root, work_item_id);
    if !directory.exists() {
        return Ok((Vec::new(), None, None));
    }
    let held = if predecessor.is_some() {
        let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())
            .map_err(|source| ObserverError::Read {
                path: root.into(),
                source,
            })?;
        let chain = journal_chain(root, &root_dir, work_item_id, &directory)?;
        #[cfg(unix)]
        {
            Some((root_dir, chain))
        }
        #[cfg(not(unix))]
        {
            let [_, _, journal] = chain;
            Some(journal)
        }
    } else {
        None
    };
    #[cfg(unix)]
    let pinned_directory = held.as_ref().map(|(_, chain)| &chain[2]);
    #[cfg(not(unix))]
    let pinned_directory = held.as_ref();
    let read_record = |path: &Path| -> Result<Value, ObserverError> {
        let Some(pinned) = pinned_directory else {
            return crate::read_json(path);
        };
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| state_error(path, "invalid amendment record filename"))?;
        let bytes = crate::read_cap_file_nofollow_bounded(
            pinned,
            name,
            path,
            cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES as u64,
        )?;
        crate::reject_duplicate_json_keys(&bytes).map_err(|message| state_error(path, message))?;
        serde_json::from_slice(&bytes).map_err(|error| state_error(path, error.to_string()))
    };
    let mut records = BTreeMap::<u64, (Option<PreparedRecord>, Option<CommittedRecord>)>::new();
    let mut visit = |name: std::ffi::OsString,
                     path: std::path::PathBuf,
                     is_file: bool|
     -> Result<(), ObserverError> {
        require_file(&path, is_file)?;
        let name = name.to_string_lossy();
        let Some((sequence, suffix)) = name.split_once('.') else {
            return Err(state_error(
                &path,
                "unrecognized Contract amendment journal entry",
            ));
        };
        let sequence = sequence
            .parse::<u64>()
            .map_err(|_| state_error(&path, "invalid Contract amendment sequence"))?;
        let suffix = suffix.strip_suffix(".json").unwrap_or_default();
        let pair = records.entry(sequence).or_default();
        match suffix {
            "prepared" if pair.0.is_none() => {
                pair.0 = Some(
                    serde_json::from_value(read_record(&path)?)
                        .map_err(|error| state_error(&path, error.to_string()))?,
                );
            }
            "committed" if pair.1.is_none() => {
                pair.1 = Some(
                    serde_json::from_value(read_record(&path)?)
                        .map_err(|error| state_error(&path, error.to_string()))?,
                );
            }
            _ => {
                return Err(state_error(
                    &path,
                    "duplicate or unknown amendment journal entry",
                ));
            }
        }
        Ok(())
    };
    match &held {
        #[cfg(unix)]
        Some((root_dir, chain)) => scan_held(
            &directory,
            &chain[2],
            || confirm_chain(root, root_dir, work_item_id, &directory, chain),
            &mut visit,
        )?,
        _ => {
            for item in fs::read_dir(&directory).map_err(|source| ObserverError::Read {
                path: directory.clone(),
                source,
            })? {
                let item = item.map_err(|source| ObserverError::Read {
                    path: directory.clone(),
                    source,
                })?;
                let path = item.path();
                let metadata =
                    fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
                        path: path.clone(),
                        source,
                    })?;
                visit(item.file_name(), path, metadata.file_type().is_file())?;
            }
        }
    }

    // Keep only the original journal handle alive after the first scan.
    #[cfg(unix)]
    let _journal = held.map(|(_, [_, _, journal])| journal);

    let mut receipts = Vec::new();
    let mut resource_transition_deferred_reviews: Vec<(u64, Digest, Digest, Digest)> = Vec::new();
    let mut previous_digest = Digest::sha256_bytes(ZERO_JOURNAL_DIGEST_SEED);
    let repository_identity = crate::repository_id(root).to_string();
    let mut pending = None;
    let mut predecessor_contract = None;
    let mut previous_delegation: Option<DelegatedDevelopmentReview> = None;
    for (expected_sequence, (sequence, (prepared, committed))) in records
        .into_iter()
        .enumerate()
        .map(|(index, record)| (index as u64 + 1, record))
    {
        if sequence != expected_sequence {
            return Err(state_error(
                &directory,
                "Contract amendment journal sequence has a gap or duplicate",
            ));
        }
        let prepared = prepared.ok_or_else(|| {
            state_error(
                &directory,
                "committed Contract amendment lacks its prepared record",
            )
        })?;
        if prepared.prepared.sequence != sequence
            || prepared.prepared.work_item_id != work_item_id
            || prepared.prepared.repository_id != repository_identity
            || prepared.prepared_digest != record_digest(&prepared.prepared, &directory)?
            || prepared.prepared.previous_journal_digest != previous_digest
            || prepared.prepared.request_digest
                != record_digest(
                    &prepared.prepared.request,
                    Path::new("contract-amendment-request"),
                )?
            || prepared.prepared.request.expected_contract_digest
                != prepared.prepared.previous_contract_digest
            || prepared.prepared.previous_contract_digest
                != record_digest(&prepared.prepared.previous_contract, Path::new("Contract"))?
            || prepared.prepared.new_contract_digest
                != record_digest(&prepared.prepared.new_contract, Path::new("Contract"))?
            || prepared.prepared.runtime.protocol_version != cockpit_protocol::PROTOCOL_VERSION
            || prepared.prepared.runtime.runtime_version.trim().is_empty()
            || policy_review_requirements(&prepared.prepared.request)?
                != prepared.prepared.policy_review_requirements
        {
            return Err(state_error(
                &directory,
                "Contract amendment prepared record failed its identity or digest chain",
            ));
        }
        match (
            &prepared.prepared.resource_transition_owner_review,
            &prepared.prepared.resource_transition_checkpoint_baseline,
            resource_transition_resource_request(&prepared.prepared.request),
        ) {
            (review, baseline, true) if review.is_some() != baseline.is_some() => {
                let (transaction_owner, expected_decision) = if let Some(review) = review {
                    resource_transition_validate_owner(
                        root,
                        work_item_id,
                        &prepared.prepared.previous_contract_digest,
                        review,
                    )?;
                    (
                        &review.transaction_owner,
                        serde_json::to_value(&review.owner)
                            .map_err(|e| state_error(&directory, e.to_string()))?,
                    )
                } else {
                    let baseline = baseline.as_ref().expect("one baseline");
                    if sequence != 1
                        || record_digest(&baseline.summary, &directory)?
                            != prepared.prepared.previous_summary_digest
                        || !resource_transition_valid_unreviewed_checkpoint(
                            root,
                            work_item_id,
                            &prepared.prepared.previous_contract_digest,
                            &baseline.summary,
                            &prepared.prepared.repository_snapshot_digest,
                        )
                    {
                        return Err(state_error(
                            &directory,
                            "resource transition checkpoint baseline invalid",
                        ));
                    }
                    (&baseline.transaction_owner, Value::Null)
                };
                let git = cockpit_git::GitRepository::discover(root)
                    .map_err(|e| state_error(&directory, e.to_string()))?;
                let topology = git
                    .topology()
                    .map_err(|e| state_error(&directory, e.to_string()))?;
                let head = topology.head.ok_or_else(|| {
                    state_error(&directory, "transition requires committed history")
                })?;
                let prepared_path = amendment_record_path(root, work_item_id, sequence, "prepared");
                let committed_path =
                    amendment_record_path(root, work_item_id, sequence, "committed");
                let prepared_bytes =
                    crate::read_governance_bytes(&prepared_path).map_err(|source| {
                        ObserverError::Read {
                            path: prepared_path.clone(),
                            source,
                        }
                    })?;
                let prepared_rel = format!(
                    ".ai/evidence/{work_item_id}.contract-amendments/{sequence:08}.prepared.json"
                );
                let pa = activation_path_history_anchor(
                    &git,
                    &head,
                    &prepared_path,
                    &prepared_rel,
                    &prepared_bytes,
                )?;
                let ca = if committed.is_some() {
                    let bytes =
                        crate::read_governance_bytes(&committed_path).map_err(|source| {
                            ObserverError::Read {
                                path: committed_path.clone(),
                                source,
                            }
                        })?;
                    let rel = format!(
                        ".ai/evidence/{work_item_id}.contract-amendments/{sequence:08}.committed.json"
                    );
                    Some(activation_path_history_anchor(
                        &git,
                        &head,
                        &committed_path,
                        &rel,
                        &bytes,
                    )?)
                } else {
                    None
                };
                let local_owner =
                    observed_activation_owner(root).ok().as_ref() == Some(transaction_owner);
                let committed_pair = pa == ActivationPathHistoryAnchor::Committed
                    && ca == Some(ActivationPathHistoryAnchor::Committed);
                let new_local = pa == ActivationPathHistoryAnchor::NotIntroduced
                    && (ca.is_none() || ca == Some(ActivationPathHistoryAnchor::NotIntroduced))
                    && local_owner;
                if !committed_pair && !new_local {
                    return Err(state_error(
                        &directory,
                        "resource transition history is not anchored to its owner",
                    ));
                }
                if new_local {
                    let summary_path =
                        root.join(format!(".ai/work-items/active/{work_item_id}.summary.json"));
                    let summary = crate::read_json(&summary_path)?;
                    if summary["decisionEvidence"] != expected_decision {
                        let evidence = &summary["decisionEvidence"];
                        let time = evidence["recordedAt"]
                            .as_str()
                            .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok());
                        let prepared_at =
                            chrono::DateTime::parse_from_rfc3339(&prepared.prepared.prepared_at)
                                .ok();
                        let digest = evidence["contractDigest"]
                            .as_str()
                            .and_then(|v| v.parse::<Digest>().ok())
                            .ok_or_else(|| {
                                state_error(&directory, "fresh review has no valid Contract digest")
                            })?;
                        let fresh = crate::governance_controls::preflight_decision_evidence_state(
                            root,
                            work_item_id,
                            &digest,
                        )
                            == crate::governance_controls::PreflightDecisionEvidenceState::Valid
                            && time.zip(prepared_at).is_some_and(|(a, b)| a >= b);
                        if !fresh {
                            return Err(state_error(
                                &directory,
                                "uncommitted transition requires exact predecessor decision or fresh current review",
                            ));
                        }
                        let preflight = evidence["preflightDecisionDigest"]
                            .as_str()
                            .and_then(|v| v.parse::<Digest>().ok())
                            .ok_or_else(|| {
                                state_error(&directory, "invalid review preflight digest")
                            })?;
                        let snapshot = evidence["repositorySnapshotDigest"]
                            .as_str()
                            .and_then(|v| v.parse::<Digest>().ok())
                            .ok_or_else(|| {
                                state_error(&directory, "invalid review snapshot digest")
                            })?;
                        resource_transition_deferred_reviews
                            .push((sequence, digest, preflight, snapshot));
                    }
                    if let Some(baseline) = baseline {
                        for key in [
                            "checkpointCount",
                            "checkpointAt",
                            "checkpointContractDigest",
                            "checkpointRepositorySnapshotDigest",
                        ] {
                            if summary[key] != baseline.summary[key] {
                                return Err(state_error(
                                    &directory,
                                    "uncommitted transition checkpoint identity changed",
                                ));
                            }
                        }
                    }
                }
            }
            (None, None, false) => {}
            _ => {
                return Err(state_error(
                    &directory,
                    "resource transition lacks exact owner review",
                ));
            }
        }
        if let Some(review) = &prepared.prepared.delegated_review {
            validate_delegated_review(root, &prepared.prepared, review)?;
            let owner_digest = record_digest(&review.owner_contract, &directory)?;
            if owner_digest != prepared.prepared.previous_contract_digest
                && previous_delegation.as_ref().is_none_or(|prior| {
                    prior.owner_review != review.owner_review
                        || prior.owner_contract != review.owner_contract
                        || prior.owner_receipt_path != review.owner_receipt_path
                })
            {
                return Err(state_error(
                    &directory,
                    "delegated owner review is not anchored to the native predecessor chain",
                ));
            }
        } else if prepared.prepared.request.development_review.is_some() {
            return Err(state_error(
                &directory,
                "technical request lacks its native delegated review",
            ));
        }
        let mut derived_contract =
            if resource_transition_resource_request(&prepared.prepared.request) {
                resource_transition_apply_resource(
                    &prepared.prepared.previous_contract,
                    &prepared.prepared.request,
                )
                .map_err(|e| state_error(&directory, e.to_string()))?
            } else {
                apply_typed_amendment(
                    &prepared.prepared.previous_contract,
                    &prepared.prepared.request,
                )
                .map_err(|errors| {
                    state_error(
                        &directory,
                        format!(
                            "prepared amendment request is invalid: {}",
                            amendment_error_message(&errors)
                        ),
                    )
                })?
            };
        if !resource_transition_resource_request(&prepared.prepared.request)
            && prepared
                .prepared
                .new_contract
                .get("requiredRuntimeCapabilities")
                .and_then(Value::as_array)
                .is_some_and(|capabilities| !capabilities.is_empty())
        {
            derived_contract =
                apply_runtime_capability_requirements(derived_contract).map_err(|errors| {
                    state_error(
                        &directory,
                        format!(
                            "prepared amendment Runtime capability requirements are invalid: {}",
                            amendment_error_message(&errors)
                        ),
                    )
                })?;
        }
        if derived_contract != prepared.prepared.new_contract {
            return Err(state_error(
                &directory,
                "prepared amendment result does not match its request",
            ));
        }
        let Some(committed) = committed else {
            if !allow_pending || pending.is_some() || sequence != records_len_hint(&directory)? {
                return Err(state_error(
                    &directory,
                    "unresolved Contract amendment transaction requires recovery",
                ));
            }
            pending = Some(prepared);
            break;
        };
        let receipt = committed.receipt;
        if committed.sequence != sequence
            || committed.prepared_digest != prepared.prepared_digest
            || receipt.sequence != sequence
            || receipt.repository_id != repository_identity
            || receipt.work_item_id != work_item_id
            || receipt.request_digest != prepared.prepared.request_digest
            || receipt.change_id != prepared.prepared.request.change_id
            || receipt.reason != prepared.prepared.request.reason
            || receipt.legacy_input_digest != prepared.prepared.legacy_input_digest
            || receipt.changed_values
                != changed_values(
                    &prepared.prepared.previous_contract,
                    &prepared.prepared.new_contract,
                    &prepared.prepared.request,
                )?
            || receipt.previous_contract_digest != prepared.prepared.previous_contract_digest
            || receipt.new_contract_digest != prepared.prepared.new_contract_digest
            || receipt.repository_snapshot_digest != prepared.prepared.repository_snapshot_digest
            || receipt.environment_observation_digest
                != prepared.prepared.environment_observation_digest
            || receipt.runtime_version != prepared.prepared.runtime.runtime_version
            || receipt.runtime_digest != prepared.prepared.runtime.runtime_digest
            || prepared
                .prepared
                .verification_started
                .is_some_and(|started| receipt.verification_started != started)
            || prepared
                .prepared
                .checkpointed
                .is_some_and(|checkpointed| receipt.checkpointed != checkpointed)
            || receipt.policy_review_required
                != (!prepared.prepared.policy_review_requirements.is_empty()
                    && prepared.prepared.delegated_review.is_none())
            || receipt.delegated_review != prepared.prepared.delegated_review
            || receipt.material_review_profile_transition
                != prepared.prepared.material_review_profile_transition
            || receipt.policy_review_requirements != prepared.prepared.policy_review_requirements
            || receipt.previous_journal_digest != previous_digest
            || journal_digest(&receipt)? != receipt.journal_digest
        {
            return Err(state_error(
                &directory,
                "Contract amendment committed record is detached from its prepared amendment or has an invalid digest chain",
            ));
        }
        previous_delegation = receipt.delegated_review.clone();
        previous_digest = receipt.journal_digest.clone();
        if predecessor == Some(&prepared.prepared.previous_contract_digest) {
            if predecessor_contract.is_some() {
                return Err(state_error(
                    &directory,
                    "historical Contract has an ambiguous predecessor position",
                ));
            }
            predecessor_contract = Some(PredecessorCandidate {
                contract: prepared.prepared.previous_contract,
                checkpointed_verification: receipt.checkpointed && receipt.verification_started,
            });
        }
        receipts.push(receipt);
    }
    for (sequence, digest, preflight, snapshot) in resource_transition_deferred_reviews {
        let Some(index) = receipts
            .iter()
            .position(|receipt| receipt.new_contract_digest == digest)
        else {
            return Err(state_error(
                &directory,
                "fresh review is not in the committed amendment chain",
            ));
        };
        if receipts[index].sequence < sequence {
            return Err(state_error(
                &directory,
                "fresh review predates resource transition",
            ));
        }
        validate_transition_chain(root, work_item_id, &receipts[..=index], Some(&digest))?;
        let resource = receipts[..=index]
            .iter()
            .rev()
            .find(|r| r.change_id.starts_with("native-resource-binding-"))
            .ok_or_else(|| state_error(&directory, "missing resource transition"))?;
        resource_transition_verify_preflight_proof(
            root,
            work_item_id,
            &digest,
            &preflight,
            &snapshot,
            &json!({"contractDigest":digest,"resourceJournalDigest":resource.journal_digest}),
        )?;
    }
    Ok((receipts, pending, predecessor_contract))
}

pub(crate) fn validated_amendment_predecessor(
    root: &Path,
    work_item_id: &str,
    predecessor: &Digest,
    current: &Digest,
) -> Result<Option<ValidatedAmendmentPredecessor>, ObserverError> {
    if predecessor == current {
        return Ok(None);
    }
    let (history, pending, contract) =
        load_history_with_predecessor(root, work_item_id, false, Some(predecessor))?;
    if pending.is_some()
        || history
            .last()
            .is_none_or(|tail| tail.new_contract_digest != *current)
    {
        return Ok(None);
    }
    validate_transition_chain(root, work_item_id, &history, Some(current))?;
    let Some(candidate) = contract else {
        return Ok(None);
    };
    if !candidate.checkpointed_verification {
        return Ok(None);
    }
    let contract: Contract = serde_json::from_value(candidate.contract)
        .map_err(|error| state_error(root, error.to_string()))?;
    if contract.repository_id != crate::repository_id(root).to_string()
        || contract.work_item_id != work_item_id
    {
        return Ok(None);
    }
    Ok(Some(ValidatedAmendmentPredecessor {
        contract,
        digest: predecessor.clone(),
    }))
}

pub(crate) fn validated_contract_transition_chain_reaches(
    root: &Path,
    work_item_id: &str,
    predecessor: &Digest,
    current: &Digest,
) -> Result<bool, ObserverError> {
    if predecessor == current {
        return Ok(true);
    }
    let (history, pending, candidate) =
        load_history_with_predecessor(root, work_item_id, false, Some(predecessor))?;
    if pending.is_some()
        || history
            .last()
            .is_none_or(|tail| tail.new_contract_digest != *current)
    {
        return Ok(false);
    }
    validate_transition_chain(root, work_item_id, &history, Some(current))?;
    let Some(candidate) = candidate else {
        return Ok(false);
    };
    if record_digest(&candidate.contract, root)? != *predecessor {
        return Ok(false);
    }
    let contract: Contract = serde_json::from_value(candidate.contract)
        .map_err(|error| state_error(root, error.to_string()))?;
    Ok(
        contract.repository_id == crate::repository_id(root).to_string()
            && contract.work_item_id == work_item_id,
    )
}

fn records_len_hint(directory: &Path) -> Result<u64, ObserverError> {
    let count = fs::read_dir(directory)
        .map_err(|source| ObserverError::Read {
            path: directory.to_path_buf(),
            source,
        })?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".prepared.json")
        })
        .count();
    Ok(count as u64)
}

pub fn read_work_item_contract_amendments(
    root: &Path,
    work_item_id: &str,
) -> Result<Vec<ContractAmendmentReceipt>, ObserverError> {
    crate::validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    let (receipts, pending) = load_history(&root, work_item_id, false)?;
    if pending.is_some() {
        return Err(state_error(
            amendment_directory(&root, work_item_id),
            "read-only amendment history cannot consume an unresolved transaction",
        ));
    }
    Ok(receipts)
}

pub(super) fn observed_inputs(root: &Path) -> Result<(Digest, Digest), ObserverError> {
    let execution = crate::RepositoryExecutionContext::capture(root)?;
    let source_snapshot = crate::snapshot_digest(execution.snapshot())?;
    let environment = crate::execution_context::execution_environment_digest_from_values(
        std::env::vars_os().collect::<Vec<_>>(),
        root,
    )?;
    let environment = environment.parse::<Digest>().map_err(|error| {
        state_error(
            root,
            format!("invalid observed environment digest: {error}"),
        )
    })?;
    Ok((source_snapshot, environment))
}

#[cfg(all(test, unix))]
mod held_scan_tests;
