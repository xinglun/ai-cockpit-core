#[path = "ordinary_cleanup_binding_rule.rs"]
mod binding_rule;
#[path = "ordinary_cleanup_custody.rs"]
mod custody;

use binding_rule::{
    ordinary_cleanup_apply_binding_matches, ordinary_cleanup_archive_matches,
    ordinary_cleanup_decimal_scan, ordinary_cleanup_effect_admitted,
    ordinary_cleanup_may_record_observed_absence, ordinary_cleanup_receipt_is_unpublished_draft,
};

use super::{
    Command, Contract, Deserialize, Digest, FinalizationErrorCode, MAX_EXTERNAL_EVIDENCE_BYTES,
    ObserverError, Path, PathBuf, RuntimeContext, Serialize, acquire_lifecycle_lock, atomic_json,
    close_decision_is_valid_for_status, contract_digest, discover_worktree_layout,
    effective_resource_context, fs, now, read_contract, read_json, repository_readiness,
    resource_finalization_decision_path, valid_git_object_id, validate_work_item_id,
    verify_resource_finalization_internal,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OrdinaryCleanupBinding {
    pub(super) schema_version: u32,
    pub(super) repository_id: String,
    pub(super) work_item_id: String,
    pub(super) contract_digest: Digest,
    pub(super) archive_manifest_digest: Digest,
    pub(super) branch: String,
    pub(super) branch_ref: String,
    pub(super) head_revision: String,
    pub(super) worktree_path: String,
    pub(super) worktree_git_dir: String,
    pub(super) worktree_id: Digest,
    pub(super) runtime_version: String,
    pub(super) runtime_digest: Digest,
    pub(super) captured_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrdinaryCleanupObservation {
    pub branch: String,
    pub worktree: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrdinaryCleanupResult {
    pub state: String,
    #[serde(default)]
    pub failure_codes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrdinaryCleanupObservationOrigin {
    ObservedAlreadyAbsent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrdinaryCleanupReceipt {
    pub schema_version: u32,
    pub operation_id: String,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub binding_digest: Digest,
    pub branch_ref: String,
    pub head_revision: String,
    pub worktree_id: Digest,
    pub sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_receipt_digest: Option<Digest>,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub observed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_origin: Option<OrdinaryCleanupObservationOrigin>,
    pub observation: OrdinaryCleanupObservation,
    pub result: OrdinaryCleanupResult,
}

pub(crate) struct ValidatedOrdinaryCleanupReceipt {
    pub(crate) receipt: OrdinaryCleanupReceipt,
    pub(crate) digest: Digest,
}

#[derive(Default)]
pub(crate) struct GitWorktreeRecord {
    pub(crate) path: Option<PathBuf>,
    pub(crate) head: Option<String>,
    pub(crate) branch_ref: Option<String>,
}

const CLEANUP_GIT_BUDGET: std::time::Duration = std::time::Duration::from_secs(30);

fn with_cleanup_git_budget<T>(operation: impl FnOnce() -> T) -> T {
    cockpit_git::with_observation_deadline(
        std::time::Instant::now() + CLEANUP_GIT_BUDGET,
        operation,
    )
}

fn cleanup_git_output(
    command: Command,
) -> Result<cockpit_git::BoundedGitOutput, cockpit_git::GitError> {
    with_cleanup_git_budget(|| cockpit_git::observation_output(command))
}

fn git_bytes(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    with_cleanup_git_budget(|| {
        let mut command = cockpit_git::observation_command();
        command.arg("-C").arg(root).args(args);
        let output = cleanup_git_output(command).ok()?;
        output.success.then_some(output.stdout)
    })
}

fn cleanup_git_text(root: &Path, args: &[&str]) -> Option<String> {
    Some(
        String::from_utf8(git_bytes(root, args)?)
            .ok()?
            .trim()
            .to_owned(),
    )
}

pub(crate) fn git_worktree_records(root: &Path) -> Result<Vec<GitWorktreeRecord>, ObserverError> {
    let output = cleanup_git_text(root, &["worktree", "list", "--porcelain"])
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot prove an exact worktree: a bounded Git worktree list did not complete successfully"
                .into(),
        })?;
    let mut records = Vec::new();
    for block in output
        .split("\n\n")
        .filter(|block| !block.trim().is_empty())
    {
        let mut record = GitWorktreeRecord::default();
        for line in block.lines() {
            if let Some(value) = line.strip_prefix("worktree ") {
                record.path = Some(PathBuf::from(value));
            } else if let Some(value) = line.strip_prefix("HEAD ") {
                record.head = Some(value.into());
            } else if let Some(value) = line.strip_prefix("branch ") {
                record.branch_ref = Some(value.into());
            }
        }
        records.push(record);
    }
    Ok(records)
}

fn ordinary_worktree_id(repository_id: &str, worktree_path: &str, git_dir: &str) -> Digest {
    Digest::sha256_bytes(
        format!("ordinary-worktree-v1\0{repository_id}\0{worktree_path}\0{git_dir}").as_bytes(),
    )
}

fn archive_bytes_are_at_head(
    root: &Path,
    work_item_id: &str,
    artifact: &str,
) -> Result<(), ObserverError> {
    let relative = format!(".ai/work-items/archive/{work_item_id}.{artifact}.json");
    let path = root.join(&relative);
    let expected = crate::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    let spec = format!("HEAD:{relative}");
    let Some(actual) = git_bytes(root, &["show", &spec]) else {
        return Err(ObserverError::State {
            path,
            message: format!(
                "ordinary close cannot prove an exact archived {artifact} at current HEAD"
            ),
        });
    };
    if actual != expected {
        return Err(ObserverError::State {
            path,
            message: format!(
                "ordinary close cannot prove exact archived {artifact} bytes at current HEAD"
            ),
        });
    }
    Ok(())
}

pub(crate) fn require_ordinary_archive_at_head(
    root: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    archive_bytes_are_at_head(root, work_item_id, "contract")?;
    archive_bytes_are_at_head(root, work_item_id, "archive")
}

pub(crate) fn capture_ordinary_cleanup_binding(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
    contract_path: &Path,
    archive_manifest_path: &Path,
    runtime: &RuntimeContext,
) -> Result<OrdinaryCleanupBinding, ObserverError> {
    require_ordinary_archive_at_head(root, work_item_id)?;

    let canonical_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let readiness = repository_readiness(&canonical_root)?;
    let layout = discover_worktree_layout(&canonical_root)?;
    let current_is_primary = layout.primary == canonical_root;
    if (current_is_primary && readiness.reserves_primary_checkout(layout.paths.len()))
        || (!current_is_primary && readiness.current_branch_is_local_primary_base())
    {
        let discovered_default = readiness
            .default_branch
            .as_deref()
            .map(|branch| format!("discovered default branch {branch}"))
            .unwrap_or_else(|| "the primary repository worktree".into());
        return Err(ObserverError::State {
            path: canonical_root,
            message: format!(
                "ordinary close requires a dedicated linked worktree on a non-default branch; current checkout is {discovered_default}; switch to the Work Item worktree before close"
            ),
        });
    }
    let records = git_worktree_records(root)?;
    let matching = records
        .into_iter()
        .filter_map(|record| {
            let path = record.path.clone()?;
            let canonical = fs::canonicalize(&path).ok()?;
            (canonical == canonical_root).then_some(record)
        })
        .collect::<Vec<_>>();
    if matching.len() != 1 {
        return Err(ObserverError::State {
            path: canonical_root,
            message: format!(
                "ordinary close requires exactly one associated worktree record for the repository root; found {}",
                matching.len()
            ),
        });
    }
    let record = &matching[0];
    let branch_ref = record
        .branch_ref
        .as_deref()
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot bind cleanup from a detached worktree".into(),
        })?;
    let branch = branch_ref
        .strip_prefix("refs/heads/")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: format!(
                "ordinary close requires an exact local branch ref, found {branch_ref}"
            ),
        })?;
    let symbolic_ref =
        cleanup_git_text(root, &["symbolic-ref", "--quiet", "HEAD"]).ok_or_else(|| {
            ObserverError::State {
                path: root.into(),
                message: "ordinary close cannot prove the current symbolic branch ref".into(),
            }
        })?;
    if symbolic_ref != branch_ref {
        return Err(ObserverError::State {
            path: root.into(),
            message: format!(
                "ordinary close branch identity mismatch: worktree records {branch_ref}, HEAD records {symbolic_ref}"
            ),
        });
    }
    let head_revision = cleanup_git_text(root, &["rev-parse", "--verify", "HEAD^{commit}"])
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot prove an exact current HEAD commit".into(),
        })?;
    if !valid_git_object_id(&head_revision)
        || record.head.as_deref() != Some(head_revision.as_str())
    {
        return Err(ObserverError::State {
            path: root.into(),
            message: "ordinary close worktree HEAD does not match the exact current HEAD commit"
                .into(),
        });
    }
    let git_dir = cleanup_git_text(root, &["rev-parse", "--absolute-git-dir"])
        .map(PathBuf::from)
        .and_then(|path| fs::canonicalize(path).ok())
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot prove a stable exact worktree Git directory".into(),
        })?;
    let worktree_path = canonical_root.display().to_string();
    let worktree_git_dir = git_dir.display().to_string();
    Ok(OrdinaryCleanupBinding {
        schema_version: 1,
        repository_id: contract.repository_id.clone(),
        work_item_id: work_item_id.into(),
        contract_digest: contract_digest(contract_path)?,
        archive_manifest_digest: Digest::sha256_bytes(
            &crate::read_governance_bytes(archive_manifest_path).map_err(|source| {
                ObserverError::Read {
                    path: archive_manifest_path.into(),
                    source,
                }
            })?,
        ),
        branch: branch.into(),
        branch_ref: branch_ref.into(),
        head_revision,
        worktree_id: ordinary_worktree_id(
            &contract.repository_id,
            &worktree_path,
            &worktree_git_dir,
        ),
        worktree_path,
        worktree_git_dir,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        captured_at: now(),
    })
}

pub(crate) fn ordinary_cleanup_binding_from_decision(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
    decision: &serde_json::Value,
) -> Result<Option<OrdinaryCleanupBinding>, ObserverError> {
    let binding_value = decision.get("ordinaryCleanupBinding");
    let digest_value = decision
        .get("ordinaryCleanupBindingDigest")
        .and_then(serde_json::Value::as_str);
    if binding_value.is_none() && digest_value.is_none() {
        return Ok(None);
    }
    let binding_value = binding_value.ok_or_else(|| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: "ordinary cleanup binding digest exists without its binding".into(),
    })?;
    let expected_digest = digest_value.ok_or_else(|| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: "ordinary cleanup binding is missing its digest".into(),
    })?;
    let actual_digest = cockpit_protocol::digest_json(binding_value)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?
        .to_string();
    if actual_digest != expected_digest {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "ordinary cleanup binding digest mismatch".into(),
        });
    }
    let binding: OrdinaryCleanupBinding =
        serde_json::from_value(binding_value.clone()).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: format!("ordinary cleanup binding is invalid: {error}"),
        })?;
    if binding.schema_version != 1
        || binding.repository_id != repository_id
        || binding.work_item_id != work_item_id
        || binding.branch_ref != format!("refs/heads/{}", binding.branch)
        || !valid_git_object_id(&binding.head_revision)
        || !Path::new(&binding.worktree_path).is_absolute()
        || !Path::new(&binding.worktree_git_dir).is_absolute()
        || Path::new(&binding.worktree_path)
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        || Path::new(&binding.worktree_git_dir)
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "ordinary cleanup binding identity fields are invalid".into(),
        });
    }
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    if !ordinary_cleanup_archive_matches!(
        binding.contract_digest,
        contract_digest(&contract_path)?,
        binding.archive_manifest_digest,
        Digest::sha256_bytes(
            &crate::read_governance_bytes(&manifest_path).map_err(|source| {
                ObserverError::Read {
                    path: manifest_path.clone(),
                    source,
                }
            },)?
        )
    ) {
        return Err(ObserverError::State {
            path: contract_path,
            message: "ordinary cleanup binding does not match the immutable archive".into(),
        });
    }
    if binding.worktree_id
        != ordinary_worktree_id(
            repository_id,
            &binding.worktree_path,
            &binding.worktree_git_dir,
        )
    {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "ordinary cleanup binding worktree identity digest mismatch".into(),
        });
    }
    let common_dir = cleanup_git_text(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .map(PathBuf::from)
    .and_then(|path| fs::canonicalize(path).ok())
    .ok_or_else(|| ObserverError::State {
        path: root.into(),
        message: "cannot prove the repository common Git directory".into(),
    })?;
    let bound_git_dir = Path::new(&binding.worktree_git_dir);
    if bound_git_dir != common_dir && !bound_git_dir.starts_with(common_dir.join("worktrees")) {
        return Err(ObserverError::State {
            path: bound_git_dir.into(),
            message:
                "ordinary cleanup binding points outside this repository's worktree identities"
                    .into(),
        });
    }
    Ok(Some(binding))
}

macro_rules! native_decimal_scan {
    ($($body:tt)*) => { $($body)* };
}

fn cleanup_draft_decimal(part: &[u8]) -> bool {
    ordinary_cleanup_decimal_scan!(native_decimal_scan, part, index, [])
}

fn is_unpublished_cleanup_draft(suffix: &str) -> bool {
    let Some((stem, draft)) = suffix
        .split_once(".json.receipt-tmp-")
        .or_else(|| suffix.split_once(".tmp-"))
    else {
        return false;
    };
    let Some((sequence, digest)) = stem.split_once('.') else {
        return false;
    };
    let Some((pid, write_id)) = draft.split_once('-') else {
        return false;
    };
    ordinary_cleanup_receipt_is_unpublished_draft!(sequence, digest, pid, write_id)
}

pub(crate) fn ordinary_cleanup_receipt_head(
    root: &Path,
    work_item_id: &str,
    binding: &OrdinaryCleanupBinding,
    binding_digest: &Digest,
) -> Result<Option<ValidatedOrdinaryCleanupReceipt>, ObserverError> {
    let decisions = root.join(".ai/decisions");
    let prefix = format!("{work_item_id}.cleanup.");
    let mut receipts = Vec::new();
    for entry in
        crate::legacy_closeout_source::read_query_directory(&decisions).map_err(|source| {
            ObserverError::Read {
                path: decisions.clone(),
                source,
            }
        })?
    {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: decisions.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(suffix) = name.strip_prefix(&prefix) else {
            continue;
        };
        if is_unpublished_cleanup_draft(suffix) {
            continue;
        }
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(ObserverError::State {
                path,
                message: "ordinary cleanup receipt must be a regular non-symlink file".into(),
            });
        }
        let suffix = name
            .strip_prefix(&prefix)
            .and_then(|value| value.strip_suffix(".json"))
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "ordinary cleanup receipt filename is malformed".into(),
            })?;
        let (sequence_text, digest_text) =
            suffix.split_once('.').ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "ordinary cleanup receipt filename is missing sequence or digest".into(),
            })?;
        let filename_sequence = sequence_text
            .parse::<u64>()
            .map_err(|_| ObserverError::State {
                path: path.clone(),
                message: "ordinary cleanup receipt filename sequence is invalid".into(),
            })?;
        let value = read_json(&path)?;
        let receipt: OrdinaryCleanupReceipt =
            serde_json::from_value(value.clone()).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: format!("ordinary cleanup receipt is invalid: {error}"),
            })?;
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
        let expected_filename_digest = digest
            .to_string()
            .strip_prefix("sha256:")
            .unwrap_or_default()
            .to_owned();
        if filename_sequence != receipt.sequence || digest_text != expected_filename_digest {
            return Err(ObserverError::State {
                path,
                message: "ordinary cleanup receipt filename does not match its content".into(),
            });
        }
        if receipt.schema_version != 1
            || receipt.repository_id != binding.repository_id
            || receipt.work_item_id != work_item_id
            || receipt.contract_digest != binding.contract_digest
            || &receipt.binding_digest != binding_digest
            || receipt.branch_ref != binding.branch_ref
            || receipt.head_revision != binding.head_revision
            || receipt.worktree_id != binding.worktree_id
            || !matches!(receipt.result.state.as_str(), "failed" | "verified")
            || (receipt.observation_origin.is_some()
                && (receipt.result.state != "verified"
                    || !receipt.result.failure_codes.is_empty()
                    || receipt.observation.branch != "removed"
                    || receipt.observation.worktree != "removed"))
        {
            return Err(ObserverError::State {
                path,
                message: "ordinary cleanup receipt identity or state is invalid".into(),
            });
        }
        receipts.push(ValidatedOrdinaryCleanupReceipt { receipt, digest });
    }
    receipts.sort_by_key(|item| item.receipt.sequence);
    let mut predecessor = None;
    for (index, item) in receipts.iter().enumerate() {
        let expected_sequence = index as u64 + 1;
        if item.receipt.sequence != expected_sequence
            || item.receipt.predecessor_receipt_digest != predecessor
        {
            return Err(ObserverError::State {
                path: decisions.clone(),
                message: "ordinary cleanup receipt chain is not contiguous and append-only".into(),
            });
        }
        predecessor = Some(item.digest.clone());
    }
    Ok(receipts.pop())
}

#[derive(Clone)]
enum OrdinaryCleanupHead {
    Bound,
    LandedCloseChild(String),
}

impl OrdinaryCleanupHead {
    fn revision<'a>(&'a self, binding: &'a OrdinaryCleanupBinding) -> &'a str {
        match self {
            Self::Bound => &binding.head_revision,
            Self::LandedCloseChild(revision) => revision,
        }
    }
}

type LocatedOrdinaryWorktree = (GitWorktreeRecord, Option<PathBuf>, Option<PathBuf>, bool);

fn locate_ordinary_worktree(record: GitWorktreeRecord) -> LocatedOrdinaryWorktree {
    let mut unknown = false;
    let Some(path) = record.path.as_ref() else {
        unknown = true;
        return (record, None, None, unknown);
    };
    let canonical_path = match fs::canonicalize(path) {
        Ok(path) => Some(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => {
            unknown = true;
            None
        }
    };
    let canonical_git_dir = if canonical_path.is_some() {
        match cleanup_git_text(path, &["rev-parse", "--absolute-git-dir"]) {
            Some(git_dir) => match fs::canonicalize(git_dir) {
                Ok(path) => Some(path),
                Err(_) => {
                    unknown = true;
                    None
                }
            },
            None => {
                unknown = true;
                None
            }
        }
    } else {
        None
    };
    (record, canonical_path, canonical_git_dir, unknown)
}

fn observe_ordinary_worktree_locations(
    root: &Path,
    mut records: Vec<GitWorktreeRecord>,
    parallel_local_observation: bool,
) -> Result<Vec<LocatedOrdinaryWorktree>, ObserverError> {
    let inherited = cockpit_git::inherited_observation_deadline();
    let parallel_deadline = inherited.filter(|_| {
        binding_rule::ordinary_cleanup_may_parallel_observe!(
            parallel_local_observation,
            inherited,
            std::time::Instant::now(),
            records.len()
        )
    });
    let Some(deadline) = parallel_deadline else {
        return Ok(records.into_iter().map(locate_ordinary_worktree).collect());
    };
    let second = records.split_off(records.len().div_ceil(2));
    let locations = |records: Vec<GitWorktreeRecord>| {
        cockpit_git::with_observation_deadline(deadline, || {
            records
                .into_iter()
                .map(locate_ordinary_worktree)
                .collect::<Vec<_>>()
        })
    };
    std::thread::scope(|scope| {
        let peer = scope.spawn(|| locations(second));
        let mut results = locations(records);
        let second = peer.join().map_err(|_| ObserverError::State {
            path: root.into(),
            message: "ordinary cleanup worktree observation did not complete".into(),
        })?;
        results.extend(second);
        Ok(results)
    })
}

fn observe_bound_ordinary_resources(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
    selected: Option<&OrdinaryCleanupHead>,
    parallel_local_observation: bool,
) -> Result<(OrdinaryCleanupObservation, OrdinaryCleanupHead), ObserverError> {
    let started = std::time::Instant::now();
    let trace = |phase: &str| {
        if parallel_local_observation {
            crate::cleanup_recheck::cleanup_observation_trace(
                phase,
                "checkpoint",
                started.elapsed(),
            );
        }
    };
    trace("observe_branch_ref");
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args([
        "for-each-ref",
        "--format=%(objectname)",
        &binding.branch_ref,
    ]);
    let branch_output =
        cockpit_git::observation_output(command).map_err(|source| ObserverError::State {
            path: root.into(),
            message: format!("cannot observe exact local branch ref: {source}"),
        })?;
    trace("observe_branch_identity");
    let (branch, head) = if branch_output.success {
        let target = String::from_utf8(branch_output.stdout)
            .map_err(|error| ObserverError::State {
                path: root.into(),
                message: format!("local branch observation is not UTF-8: {error}"),
            })?
            .trim()
            .to_owned();
        let head = selected.cloned().unwrap_or_else(|| {
            if target != binding.head_revision
                && valid_git_object_id(&target)
                && prove_landed_ordinary_close_child(root, binding, &target).is_some()
            {
                OrdinaryCleanupHead::LandedCloseChild(target.clone())
            } else {
                OrdinaryCleanupHead::Bound
            }
        });
        let branch = if target.is_empty() {
            "removed"
        } else if target == head.revision(binding) {
            "present"
        } else {
            "identity_conflict"
        };
        (branch, head)
    } else {
        return Err(ObserverError::State {
            path: root.into(),
            message: format!(
                "cannot distinguish an absent local branch from Git observation failure: {}",
                String::from_utf8_lossy(&branch_output.stderr).trim()
            ),
        });
    };

    let mut associated = Vec::new();
    let mut observation_unknown = false;
    trace("observe_worktree_inventory");
    let records = git_worktree_records(root)?;
    trace("observe_worktree_locations");
    for (record, canonical_path, canonical_git_dir, unknown) in
        observe_ordinary_worktree_locations(root, records, parallel_local_observation)?
    {
        observation_unknown |= unknown;
        if canonical_path
            .as_ref()
            .is_some_and(|path| path == Path::new(&binding.worktree_path))
            || canonical_git_dir
                .as_ref()
                .is_some_and(|path| path == Path::new(&binding.worktree_git_dir))
        {
            associated.push((record, canonical_path, canonical_git_dir));
        }
    }
    trace("observe_worktree_presence");
    let worktree = if associated.len() > 1 {
        "identity_conflict"
    } else if let Some((record, path, git_dir)) = associated.first() {
        if path.as_deref() == Some(Path::new(&binding.worktree_path))
            && git_dir.as_deref() == Some(Path::new(&binding.worktree_git_dir))
            && record.branch_ref.as_deref() == Some(binding.branch_ref.as_str())
            && record.head.as_deref() == Some(head.revision(binding))
        {
            "present"
        } else if observation_unknown {
            "unknown"
        } else {
            "identity_conflict"
        }
    } else {
        let worktree_path = match fs::symlink_metadata(&binding.worktree_path) {
            Ok(_) => Some(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        };
        let worktree_git_dir = match fs::symlink_metadata(&binding.worktree_git_dir) {
            Ok(_) => Some(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        };
        if worktree_path == Some(true) || worktree_git_dir == Some(true) {
            "identity_conflict"
        } else if worktree_path.is_none() || worktree_git_dir.is_none() || observation_unknown {
            "unknown"
        } else {
            "removed"
        }
    };
    trace("observe_resources_complete");
    Ok((
        OrdinaryCleanupObservation {
            branch: branch.into(),
            worktree: worktree.into(),
        },
        head,
    ))
}

pub fn record_ordinary_cleanup_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    record_ordinary_cleanup_with_caller(root, work_item_id, runtime, None)
}

use cockpit_core::cleanup_policy::{CleanupPresence, LocalCleanupStep};

fn cleanup_presence(value: &str) -> CleanupPresence {
    match value {
        "present" => CleanupPresence::Present,
        "removed" => CleanupPresence::Removed,
        _ => CleanupPresence::Uncertain,
    }
}

fn next_local_cleanup(observation: &OrdinaryCleanupObservation) -> LocalCleanupStep {
    cockpit_core::cleanup_policy::next_local_cleanup(
        cleanup_presence(&observation.branch),
        cleanup_presence(&observation.worktree),
    )
}

fn cleanup_hold(root: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: root.to_path_buf(),
        message: message.into(),
    }
}

fn require_landed_local_closeout(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
) -> Result<String, ObserverError> {
    let readiness = repository_readiness(root)?;
    let base = readiness
        .default_branch
        .as_deref()
        .ok_or_else(|| cleanup_hold(root, "cleanup needs an identified development base"))?;
    let base_ref = format!("refs/heads/{base}");
    if discover_worktree_layout(root)?.primary != root
        || readiness.current_branch.as_deref() != Some(base)
        || binding.branch_ref == base_ref
    {
        return Err(cleanup_hold(
            root,
            "cleanup must resume from the primary development base, never its target",
        ));
    }
    require_ordinary_archive_at_head(root, &binding.work_item_id)?;
    let relative = format!(".ai/decisions/{}.close.json", binding.work_item_id);
    let path = root.join(&relative);
    let bytes = crate::read_governance_bytes(&path)
        .map_err(|source| ObserverError::Read { path, source })?;
    if git_bytes(root, &["show", &format!("HEAD:{relative}")]).as_deref() != Some(bytes.as_slice())
    {
        return Err(cleanup_hold(
            root,
            "cleanup waits for the exact close decision to reach the development base",
        ));
    }
    Ok(base_ref)
}

fn prove_landed_ordinary_close_child(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
    child: &str,
) -> Option<()> {
    use cockpit_git::{GitRepository, with_read_only_observation};

    const MAX_GIT_BYTES: usize = 4096;
    with_read_only_observation(|| {
        let base = require_landed_local_closeout(root, binding).ok()?;
        let git = GitRepository::discover(root).ok()?;
        let common = git.topology().ok()?.common_dir;
        if std::env::var_os("GIT_GRAFT_FILE").is_some()
            || !matches!(fs::symlink_metadata(common.join("info/grafts")), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        {
            return None;
        }
        let primary = git.committed_head_bounded().ok()?;
        if git.exact_commit_ref_bounded(&base, MAX_GIT_BYTES).ok()? != primary
            || git
                .commit_parent_oids_bounded(child, MAX_GIT_BYTES)
                .ok()?
                .as_slice()
                != [binding.head_revision.as_str()]
            || !git
                .is_ancestor_bounded(child, &primary, MAX_GIT_BYTES)
                .ok()?
        {
            return None;
        }

        let close_name = format!("{}.close.json", binding.work_item_id);
        let close_relative = format!(".ai/decisions/{close_name}");
        let inherited = git
            .committed_path_bounded(&binding.head_revision, &close_relative, MAX_GIT_BYTES)
            .ok()?;
        if !inherited.success || !inherited.stdout.is_empty() {
            return None;
        }
        let close_blob = |revision: &str| {
            let tree = git
                .committed_path_bounded(revision, &close_relative, MAX_GIT_BYTES)
                .ok()?;
            if !tree.success {
                return None;
            }
            let entry = std::str::from_utf8(tree.stdout.strip_suffix(&[0])?).ok()?;
            let (metadata, literal_path) = entry.split_once('\t')?;
            let oid = metadata.strip_prefix("100644 blob ")?;
            (literal_path == close_relative && valid_git_object_id(oid)).then(|| oid.to_owned())
        };
        let child_blob = close_blob(child)?;
        if close_blob(&primary)? != child_blob {
            return None;
        }
        let bytes = git
            .blob_bounded(&child_blob, MAX_EXTERNAL_EVIDENCE_BYTES)
            .ok()?;
        if !bytes.success {
            return None;
        }
        for artifact in ["contract", "archive"] {
            let relative = format!(
                ".ai/work-items/archive/{}.{artifact}.json",
                binding.work_item_id
            );
            if crate::committed_archive_record(&git, child, &relative)?
                != crate::committed_archive_record(&git, &primary, &relative)?
            {
                return None;
            }
        }

        let pinned = crate::legacy_closeout_source::PinnedRoot::open(root).ok()?;
        let ai_path = root.join(".ai");
        let decisions_path = ai_path.join("decisions");
        let close_path = decisions_path.join(&close_name);
        let read_close = || {
            let ai = crate::open_cap_directory_nofollow_strict(
                &pinned.directory().ok()?,
                ".ai",
                &ai_path,
            )
            .ok()?;
            let decisions =
                crate::open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path)
                    .ok()?;
            crate::legacy_closeout_source::read_regular_cap_bounded(
                &decisions,
                &close_name,
                &close_path,
                MAX_EXTERNAL_EVIDENCE_BYTES as u64,
            )
            .ok()
        };
        let close = crate::parse_governance_json(&close_path, &bytes.stdout).ok()?;
        if !matches!(
            close["humanDecision"].as_str(),
            Some("approved" | "confirmed")
        ) || ordinary_cleanup_binding_from_decision(
            root,
            &binding.work_item_id,
            &binding.repository_id,
            &close,
        )
        .ok()??
            != *binding
            || !close_decision_is_valid_for_status(
                root,
                &binding.work_item_id,
                &binding.repository_id,
            )
            || read_close()? != bytes.stdout
        {
            return None;
        }

        let excluded = format!(":(exclude,literal){close_relative}");
        let mut command = cockpit_git::observation_command();
        command.arg("-C").arg(root).args([
            "--no-replace-objects",
            "diff",
            "--quiet",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--ignore-submodules=none",
            &binding.head_revision,
            child,
            "--",
            &excluded,
        ]);
        if !cleanup_git_output(command).ok()?.success
            || git.committed_head_bounded().ok()? != primary
            || git.exact_commit_ref_bounded(&base, MAX_GIT_BYTES).ok()? != primary
            || read_close()? != bytes.stdout
            || pinned.require_current().is_err()
        {
            return None;
        }
        Some(())
    })
}

fn require_durable_local_cleanup(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
    selected: &OrdinaryCleanupHead,
) -> Result<(), ObserverError> {
    if let OrdinaryCleanupHead::LandedCloseChild(child) = selected {
        return prove_landed_ordinary_close_child(root, binding, child).ok_or_else(|| {
            cleanup_hold(root, "the exact authorized close-only child is no longer proven on the primary development base")
        });
    }
    let base_ref = require_landed_local_closeout(root, binding)?;
    if git_bytes(
        root,
        &[
            "merge-base",
            "--is-ancestor",
            &binding.head_revision,
            &base_ref,
        ],
    )
    .is_none()
    {
        return Err(cleanup_hold(
            root,
            "cleanup waits for the exact closed revision to reach the development base",
        ));
    }
    Ok(())
}

enum OrdinaryCleanupExecution {
    Verified(OrdinaryCleanupObservation),
    HeldUnpreservedFiles(OrdinaryCleanupObservation),
    HeldCleanlinessUnknown(OrdinaryCleanupObservation),
}

fn ordinary_worktree_cleanup_ready(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
    preserve: Option<&Digest>,
) -> Option<bool> {
    let worktree = Path::new(&binding.worktree_path);
    let output = git_bytes(
        worktree,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
        ],
    )?;
    if output.is_empty() {
        return Some(true);
    }
    let mut recording_paths = Vec::new();
    for entry in output
        .strip_suffix(&[0])
        .unwrap_or(&output)
        .split(|byte| *byte == 0)
    {
        let Some(path) = entry
            .strip_prefix(b"!! ")
            .and_then(|path| std::str::from_utf8(path).ok())
        else {
            return Some(false);
        };
        if crate::lifecycle_lock_guard::is_regenerable_initialization_file(worktree, path) {
            continue;
        }
        recording_paths.push(path);
    }
    if recording_paths.is_empty() {
        return Some(true);
    }
    custody::ready_for_cleanup(root, binding, &recording_paths, preserve).ok()
}

fn apply_ordinary_cleanup_effect(
    subject: &Path,
    operation: &str,
    preconditions: bool,
    require_current_authority: &impl Fn() -> Result<(), ObserverError>,
    effect: impl FnOnce() -> bool,
) -> Result<(), ObserverError> {
    let authorization = if preconditions {
        Some(require_current_authority())
    } else {
        None
    };
    if let Some(Err(error)) = authorization {
        return Err(error);
    }
    if !ordinary_cleanup_effect_admitted!(preconditions, authorization) || !effect() {
        return Err(cleanup_hold(subject, operation));
    }
    Ok(())
}

fn execute_bound_local_cleanup(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
    cleanup_binding_digest: &Digest,
    require_current_authority: &impl Fn() -> Result<(), ObserverError>,
) -> Result<OrdinaryCleanupExecution, ObserverError> {
    require_landed_local_closeout(root, binding)?;
    let (initial, selected) = observe_bound_ordinary_resources(root, binding, None, false)?;
    let mut step = next_local_cleanup(&initial);
    if step == LocalCleanupStep::Complete {
        return Ok(OrdinaryCleanupExecution::Verified(initial));
    }
    require_durable_local_cleanup(root, binding, &selected)?;
    if step == LocalCleanupStep::RemoveWorktree {
        let worktree = Path::new(&binding.worktree_path);
        match ordinary_worktree_cleanup_ready(root, binding, Some(cleanup_binding_digest)) {
            Some(true) => {}
            Some(false) => return Ok(OrdinaryCleanupExecution::HeldUnpreservedFiles(initial)),
            None => return Ok(OrdinaryCleanupExecution::HeldCleanlinessUnknown(initial)),
        }
        if matches!(&selected, OrdinaryCleanupHead::LandedCloseChild(_)) {
            require_durable_local_cleanup(root, binding, &selected)?;
        }
        let ready = next_local_cleanup(
            &observe_bound_ordinary_resources(root, binding, Some(&selected), false)?.0,
        ) == LocalCleanupStep::RemoveWorktree
            && ordinary_worktree_cleanup_ready(root, binding, Some(cleanup_binding_digest))
                == Some(true);
        apply_ordinary_cleanup_effect(
            worktree,
            "cleanup target changed or Git refused to remove the worktree without force",
            ready,
            require_current_authority,
            || git_bytes(root, &["worktree", "remove", "--", &binding.worktree_path]).is_some(),
        )?;
        step = next_local_cleanup(
            &observe_bound_ordinary_resources(root, binding, Some(&selected), false)?.0,
        );
    }
    if step == LocalCleanupStep::RemoveBranch {
        require_durable_local_cleanup(root, binding, &selected)?;
        let branch_not_checked_out = !git_worktree_records(root)?
            .iter()
            .any(|entry| entry.branch_ref.as_deref() == Some(binding.branch_ref.as_str()));
        apply_ordinary_cleanup_effect(
            root,
            "cleanup branch is checked out or its revision changed",
            branch_not_checked_out,
            require_current_authority,
            || {
                git_bytes(
                    root,
                    &[
                        "update-ref",
                        "-d",
                        &binding.branch_ref,
                        selected.revision(binding),
                    ],
                )
                .is_some()
            },
        )?;
    } else if step != LocalCleanupStep::Complete {
        return Err(cleanup_hold(
            root,
            "cleanup held because the exact resource identities changed or could not be observed",
        ));
    }
    let actual = observe_bound_ordinary_resources(root, binding, Some(&selected), false)?.0;
    if next_local_cleanup(&actual) != LocalCleanupStep::Complete {
        return Err(cleanup_hold(
            root,
            "cleanup has not verified both resources absent",
        ));
    }
    Ok(OrdinaryCleanupExecution::Verified(actual))
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OrdinaryCleanupContinuation {
    Ready { apply: OrdinaryCleanupInvocation },
    AwaitingLandedCloseout,
    HeldUnpreservedFiles,
    AuthorizationRequired,
    Unconfirmed,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrdinaryCleanupInvocation {
    pub(super) work_item_id: String,
    pub(super) apply_binding: Digest,
    pub(super) mcp_tool: &'static str,
    pub(super) cli_arguments: Vec<String>,
}

pub fn ordinary_cleanup_continuation_with_caller(
    root: &Path,
    snapshot: &cockpit_protocol::WorkItemStatusSnapshot,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Option<OrdinaryCleanupContinuation> {
    with_cleanup_git_budget(|| ordinary_cleanup_continuation(root, snapshot, runtime, caller))
}

fn ordinary_cleanup_continuation(
    root: &Path,
    snapshot: &cockpit_protocol::WorkItemStatusSnapshot,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Option<OrdinaryCleanupContinuation> {
    use OrdinaryCleanupContinuation::*;
    if snapshot.lifecycle_phase != "closed"
        || !snapshot
            .safe_actions
            .iter()
            .any(|action| action == "cleanup_auxiliary_resources")
    {
        return None;
    }

    let id = &snapshot.work_item_id;
    let plan = (|| -> Result<Option<OrdinaryCleanupContinuation>, ObserverError> {
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let decision = read_json(&root.join(".ai/decisions").join(format!("{id}.close.json")))?;
        let Some(binding) =
            ordinary_cleanup_binding_from_decision(&root, id, &snapshot.repository_id, &decision)?
        else {
            return Ok(None);
        };
        if crate::task_authorization::require_task_caller(
            &root,
            id,
            "cleanup_auxiliary_resources",
            runtime,
            caller,
        )
        .is_err()
        {
            return Ok(Some(AuthorizationRequired));
        }
        if require_landed_local_closeout(&root, &binding).is_err() {
            return Ok(Some(AwaitingLandedCloseout));
        }
        let (state, selected) = observe_bound_ordinary_resources(&root, &binding, None, false)?;
        let step = next_local_cleanup(&state);
        if step != LocalCleanupStep::Complete
            && require_durable_local_cleanup(&root, &binding, &selected).is_err()
        {
            return Ok(Some(Unconfirmed));
        }
        match step {
            LocalCleanupStep::Complete | LocalCleanupStep::RemoveBranch => {}
            LocalCleanupStep::RemoveWorktree => {
                match ordinary_worktree_cleanup_ready(&root, &binding, None) {
                    Some(true) => {}
                    Some(false) => return Ok(Some(HeldUnpreservedFiles)),
                    None => return Ok(Some(Unconfirmed)),
                }
            }
            _ => return Ok(Some(Unconfirmed)),
        }
        let value = serde_json::to_value(binding).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: root,
                message: error.to_string(),
            })?;
        Ok(Some(Ready {
            apply: OrdinaryCleanupInvocation {
                work_item_id: id.clone(),
                cli_arguments: vec![
                    "work-item".into(),
                    "ordinary-cleanup".into(),
                    "--id".into(),
                    id.clone(),
                    "--apply-binding".into(),
                    digest.to_string(),
                ],
                apply_binding: digest,
                mcp_tool: "work_item_ordinary_cleanup",
            },
        }))
    })();
    plan.unwrap_or(Some(Unconfirmed))
}

pub fn resume_ordinary_cleanup_with_caller(
    root: &Path,
    work_item_id: &str,
    expected_binding: &Digest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    ordinary_cleanup_with_caller(
        root,
        work_item_id,
        runtime,
        caller,
        Some(expected_binding),
        false,
    )
}

pub fn record_ordinary_cleanup_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    ordinary_cleanup_with_caller(root, work_item_id, runtime, caller, None, false)
}

fn optional_absence_hold(root: &Path, reason: &str) -> ObserverError {
    ObserverError::State {
        path: root.to_path_buf(),
        message: reason.into(),
    }
}

pub(crate) fn record_ordinary_cleanup_if_already_absent(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    ordinary_cleanup_with_caller(root, work_item_id, runtime, None, None, true)
}

fn ordinary_cleanup_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    expected_binding: Option<&Digest>,
    already_absent_only: bool,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    with_cleanup_git_budget(|| {
        ordinary_cleanup_within_budget(
            root,
            work_item_id,
            runtime,
            caller,
            expected_binding,
            already_absent_only,
        )
    })
}

fn ordinary_cleanup_within_budget(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    expected_binding: Option<&Digest>,
    already_absent_only: bool,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    let trace_start = std::time::Instant::now();
    let trace = |phase: &str| {
        if already_absent_only {
            crate::cleanup_recheck::cleanup_observation_trace(
                phase,
                "checkpoint",
                trace_start.elapsed(),
            );
        }
    };
    trace("validate_work_item");
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    trace("lifecycle_lock");
    let lifecycle_lock = if already_absent_only {
        crate::lifecycle_lock_guard::acquire_for(
            &root,
            work_item_id,
            crate::lifecycle_lock_guard::WriterPurpose::OptionalCleanupObservation,
        )?
    } else {
        acquire_lifecycle_lock(&root, work_item_id)?
    };
    let require_current_authority = || {
        crate::task_authorization::require_task_caller(
            &root,
            work_item_id,
            "cleanup_auxiliary_resources",
            runtime,
            caller,
        )
    };
    trace("read_current_authority");
    let authorization = if already_absent_only {
        require_current_authority()
    } else {
        require_current_authority()?;
        Ok(())
    };
    trace("read_contract");
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let close_authority_source =
        crate::final_effect_authority::ExactCloseAuthoritySource::new(work_item_id);
    let pinned_close = expected_binding
        .map(|_| close_authority_source.read(&root))
        .transpose()?;
    let contract = match &pinned_close {
        Some(pinned) => {
            crate::contract_readiness::parse_contract_document(&pinned.contract, &contract_path)?
                .contract
        }
        None => read_contract(&contract_path)?,
    };
    trace("resource_context");
    if effective_resource_context(&root, work_item_id, &contract)?.is_some() {
        return Err(ObserverError::State {
            path: contract_path,
            message: "ordinary post-close cleanup is not available for provider-bound Work Items"
                .into(),
        });
    }
    trace("read_close_decision");
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let decision = match &pinned_close {
        Some(pinned) => crate::parse_governance_json(&close_path, &pinned.close)?,
        None => read_json(&close_path)?,
    };
    trace("resolve_cleanup_binding");
    let binding = ordinary_cleanup_binding_from_decision(
        &root,
        work_item_id,
        &contract.repository_id,
        &decision,
    )?
    .ok_or_else(|| ObserverError::State {
        path: close_path.clone(),
        message: "historical close lacks a Runtime-owned ordinary cleanup binding; cleanup is unsupported"
            .into(),
    })?;
    trace("validate_close_decision");
    if !close_decision_is_valid_for_status(&root, work_item_id, &contract.repository_id) {
        return Err(ObserverError::State {
            path: close_path,
            message: "ordinary cleanup requires a valid closed decision".into(),
        });
    }
    let binding_value = serde_json::to_value(&binding).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let binding_digest =
        cockpit_protocol::digest_json(&binding_value).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
    trace("read_predecessor_receipt");
    let predecessor =
        ordinary_cleanup_receipt_head(&root, work_item_id, &binding, &binding_digest)?;
    let (observation, hold_code) = if already_absent_only {
        trace("writer_readiness");
        let readiness = lifecycle_lock.require_cleanup_observation_ready(&root, work_item_id);
        if let Err(error) = readiness {
            return Err(error);
        }
        if authorization.is_err() {
            return Err(optional_absence_hold(
                &root,
                "ordinary_cleanup_original_authority_unavailable",
            ));
        }
        trace("observe_resources");
        let observed = observe_bound_ordinary_resources(&root, &binding, None, true)
            .map_err(|_| optional_absence_hold(&root, "ordinary_cleanup_identity_unconfirmed"))?
            .0;
        trace("resources_observed");
        let branch = cleanup_presence(&observed.branch);
        let worktree = cleanup_presence(&observed.worktree);
        if branch != CleanupPresence::Removed || worktree != CleanupPresence::Removed {
            let reason = if [observed.branch.as_str(), observed.worktree.as_str()]
                .iter()
                .any(|state| !matches!(*state, "present" | "removed"))
            {
                "ordinary_cleanup_identity_unconfirmed"
            } else {
                "ordinary_cleanup_resources_still_present"
            };
            return Err(optional_absence_hold(&root, reason));
        }
        trace("confirm_landed");
        let landed = require_durable_local_cleanup(&root, &binding, &OrdinaryCleanupHead::Bound);
        trace("landed_confirmed");
        if !ordinary_cleanup_may_record_observed_absence!(
            readiness,
            authorization,
            landed,
            branch,
            worktree,
            binding.repository_id,
            contract.repository_id,
            binding.work_item_id,
            work_item_id
        ) {
            return Err(optional_absence_hold(
                &root,
                "ordinary_cleanup_closeout_unconfirmed",
            ));
        }
        (observed, None)
    } else if let Some(expected) = expected_binding {
        if !ordinary_cleanup_apply_binding_matches!(expected, &binding_digest) {
            return Err(cleanup_hold(
                &root,
                "cleanup approval does not match the current binding",
            ));
        }
        let pinned_close = pinned_close.as_ref().ok_or_else(|| {
            cleanup_hold(
                &root,
                crate::FinalEffectAuthorityRefusal::Unavailable.guidance(),
            )
        })?;
        let approved_authority = pinned_close.authority(&binding_digest);
        let require_exact_current_authority = || {
            require_current_authority()?;
            approved_authority
                .require_current(close_authority_source.observe(&root, &binding_digest))
                .map_err(|refusal| cleanup_hold(&root, refusal.guidance()))
        };
        match execute_bound_local_cleanup(
            &root,
            &binding,
            &binding_digest,
            &require_exact_current_authority,
        )? {
            OrdinaryCleanupExecution::Verified(observation) => (observation, None),
            OrdinaryCleanupExecution::HeldUnpreservedFiles(observation) => {
                (observation, Some("worktree_unpreserved_files"))
            }
            OrdinaryCleanupExecution::HeldCleanlinessUnknown(observation) => {
                (observation, Some("worktree_cleanliness_unknown"))
            }
        }
    } else {
        (
            observe_bound_ordinary_resources(&root, &binding, None, false)?.0,
            None,
        )
    };
    let mut failure_codes = Vec::new();
    if observation.branch != "removed" {
        failure_codes.push(format!("local_branch_{}", observation.branch));
    }
    if observation.worktree != "removed" {
        failure_codes.push(format!("worktree_{}", observation.worktree));
    }
    if let Some(code) = hold_code {
        failure_codes.push(code.into());
    }
    let state = if failure_codes.is_empty() {
        "verified"
    } else {
        "failed"
    };
    if (expected_binding.is_some() || already_absent_only)
        && let Some(head) = predecessor.as_ref()
        && head.receipt.observation == observation
        && head.receipt.result.state == state
        && head.receipt.result.failure_codes == failure_codes
    {
        return Ok(head.receipt.clone());
    }
    let sequence = predecessor
        .as_ref()
        .map_or(1, |head| head.receipt.sequence + 1);
    let observed_at = now();
    let operation_id = Digest::sha256_bytes(
        format!(
            "ordinary-cleanup-v1\0{}\0{work_item_id}\0{sequence}\0{observed_at}",
            binding.repository_id
        )
        .as_bytes(),
    )
    .to_string();
    let receipt = OrdinaryCleanupReceipt {
        schema_version: 1,
        operation_id,
        repository_id: binding.repository_id.clone(),
        work_item_id: work_item_id.into(),
        contract_digest: binding.contract_digest.clone(),
        binding_digest,
        branch_ref: binding.branch_ref.clone(),
        head_revision: binding.head_revision.clone(),
        worktree_id: binding.worktree_id.clone(),
        sequence,
        predecessor_receipt_digest: predecessor.map(|head| head.digest),
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        observed_at,
        observation_origin: already_absent_only
            .then_some(OrdinaryCleanupObservationOrigin::ObservedAlreadyAbsent),
        observation,
        result: OrdinaryCleanupResult {
            state: state.into(),
            failure_codes,
        },
    };
    let value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let digest = cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let digest_text = digest.to_string();
    let digest_suffix = digest_text.strip_prefix("sha256:").unwrap_or(&digest_text);
    let path = root.join(".ai/decisions").join(format!(
        "{work_item_id}.cleanup.{sequence:06}.{digest_suffix}.json"
    ));
    if fs::symlink_metadata(&path).is_ok() {
        return Err(ObserverError::State {
            path,
            message: "ordinary cleanup receipt already exists".into(),
        });
    }
    if already_absent_only {
        use crate::evidence_store::{
            open_cap_directory_nofollow_strict, write_cap_immutable_checked,
        };
        use crate::legacy_closeout_source::{PinnedRoot, directory_identity};

        let pinned = PinnedRoot::open(&root)?;
        let ai_path = root.join(".ai");
        let decisions_path = ai_path.join("decisions");
        let open_decisions = || {
            let ai = open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
            open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path)
        };
        let decisions = open_decisions()?;
        let identity = directory_identity(&decisions_path, &decisions)?;
        let ready = || {
            lifecycle_lock.require_cleanup_observation_ready(&root, work_item_id)?;
            pinned.require_current()?;
            if directory_identity(&decisions_path, &open_decisions()?)? != identity {
                return Err(cleanup_hold(&root, "cleanup receipt directory changed"));
            }
            crate::task_authorization::require_task_caller(
                &root,
                work_item_id,
                "cleanup_auxiliary_resources",
                runtime,
                None,
            )
        };
        ready()?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| cleanup_hold(&root, "invalid cleanup receipt filename"))?;
        let bytes = serde_json::to_vec_pretty(&value)
            .map_err(|error| cleanup_hold(&root, &error.to_string()))?;
        write_cap_immutable_checked(&decisions, name, &path, &bytes, ready)?;
        ready()?;
    } else {
        atomic_json(&path, &value)?;
    }
    Ok(receipt)
}

pub(crate) fn resource_cleanup_completion_state(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
    close_decision_valid: bool,
    runtime: &RuntimeContext,
) -> String {
    let resource_bound = match effective_resource_context(root, work_item_id, contract) {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(_) => return "unknown".into(),
    };
    if resource_bound {
        return match verify_resource_finalization_internal(root, work_item_id, Some(runtime)) {
            Ok(value) if matches!(value["disposition"].as_str(), Some("deleted" | "abandoned")) => {
                "verified".into()
            }
            Ok(_) => "pending".into(),
            Err(ObserverError::FinalizationObservation {
                code: FinalizationErrorCode::CleanupPending,
                ..
            }) => "pending".into(),
            Err(ObserverError::FinalizationObservation { code, .. })
                if code.historical_unverifiable_reason().is_some() =>
            {
                "held".into()
            }
            Err(_) if resource_finalization_decision_path(root, work_item_id).exists() => {
                "failed".into()
            }
            Err(_) => "pending".into(),
        };
    }
    if !close_decision_valid {
        return "not_started".into();
    }
    let path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let Ok(decision) = read_json(&path) else {
        return "unknown".into();
    };
    match ordinary_cleanup_binding_from_decision(
        root,
        work_item_id,
        &contract.repository_id,
        &decision,
    ) {
        Ok(Some(binding)) => {
            let Ok(binding_value) = serde_json::to_value(&binding) else {
                return "unknown".into();
            };
            let Ok(binding_digest) = cockpit_protocol::digest_json(&binding_value) else {
                return "unknown".into();
            };
            match ordinary_cleanup_receipt_head(root, work_item_id, &binding, &binding_digest) {
                Ok(Some(head)) => head.receipt.result.state,
                Ok(None) => "pending".into(),
                Err(_) => "unknown".into(),
            }
        }
        Ok(None) => "unsupported".into(),
        Err(_) => "unknown".into(),
    }
}

#[cfg(test)]
mod effect_boundary_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn changed_close_stops_only_the_remaining_real_git_cleanup_effect() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let linked = root.join("linked");
        let other = root.join("other");
        let git = |args: &[&str]| {
            with_cleanup_git_budget(|| {
                let started = std::time::Instant::now();
                let mut command = cockpit_git::observation_command();
                command.arg("-C").arg(&root).args(args);
                let output = cleanup_git_output(command).unwrap_or_else(|error| {
                    panic!(
                        "local test Git operation {args:?} failed after {:?}: {error:?}",
                        started.elapsed()
                    )
                });
                assert!(
                    output.success,
                    "local test Git operation {args:?} failed after {:?}: stderr={:?}",
                    started.elapsed(),
                    String::from_utf8_lossy(&output.stderr[..output.stderr.len().min(4096)])
                );
                output.stdout
            })
        };
        git(&["init", "-qb", "main"]);
        fs::write(root.join("README.md"), "controlled cleanup fixture\n").unwrap();
        git(&["add", "README.md"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture baseline",
        ]);
        git(&["worktree", "add", "-qb", "cleanup", "linked", "HEAD"]);
        git(&["worktree", "add", "-qb", "unrelated", "other", "HEAD"]);
        assert!(linked.is_dir());
        assert!(other.is_dir());
        let original = String::from_utf8(git(&["rev-parse", "refs/heads/cleanup"])).unwrap();
        let original = original.trim();
        let unrelated = git(&["rev-parse", "refs/heads/unrelated"]);
        fs::create_dir_all(root.join(".ai/work-items/archive")).unwrap();
        fs::create_dir_all(root.join(".ai/decisions")).unwrap();
        const WI: &str = "WI-BOUND-CLOSE";
        let contract = root.join(".ai/work-items/archive/WI-BOUND-CLOSE.contract.json");
        let close = root.join(".ai/decisions/WI-BOUND-CLOSE.close.json");
        fs::write(&contract, b"exact admitted archived Contract").unwrap();
        let close_bytes = b"exact admitted close evidence";
        fs::write(&close, close_bytes).unwrap();
        let source = crate::final_effect_authority::ExactCloseAuthoritySource::new(WI);
        let apply = Digest::sha256_bytes(b"exact apply binding");
        let approved = source.read(&root).unwrap().authority(&apply);
        let current = || {
            approved
                .require_current(source.observe(&root, &apply))
                .map_err(|refusal| cleanup_hold(&root, refusal.guidance()))
        };

        apply_ordinary_cleanup_effect(&linked, "worktree held", linked.is_dir(), &current, || {
            git_bytes(&root, &["worktree", "remove", "--", "linked"]).is_some()
        })
        .unwrap();
        assert!(!linked.exists());

        fs::write(&close, b"unreviewed changed close evidence").unwrap();
        let delete_branch =
            || git_bytes(&root, &["update-ref", "-d", "refs/heads/cleanup", original]).is_some();
        let stopped =
            apply_ordinary_cleanup_effect(&root, "branch held", true, &current, delete_branch)
                .unwrap_err();
        assert!(
            stopped
                .to_string()
                .contains("exact effect approval changed"),
            "{stopped}"
        );
        assert_eq!(
            git(&["rev-parse", "refs/heads/cleanup"]),
            format!("{original}\n").as_bytes()
        );
        assert_eq!(git(&["rev-parse", "refs/heads/unrelated"]), unrelated);
        assert!(other.exists());

        fs::remove_file(&close).unwrap();
        let unknown =
            apply_ordinary_cleanup_effect(&root, "branch held", true, &current, delete_branch)
                .unwrap_err();
        assert!(
            unknown.to_string().contains("could not be verified"),
            "{unknown}"
        );
        assert!(!linked.exists());
        fs::write(&close, close_bytes).unwrap();
        assert_eq!(
            next_local_cleanup(&OrdinaryCleanupObservation {
                branch: "present".into(),
                worktree: "removed".into()
            }),
            LocalCleanupStep::RemoveBranch
        );
        apply_ordinary_cleanup_effect(&root, "branch held", true, &current, delete_branch).unwrap();
        assert!(git(&["branch", "--list", "cleanup"]).is_empty());
        assert_eq!(git(&["rev-parse", "refs/heads/unrelated"]), unrelated);
        assert!(other.exists());
    }

    #[test]
    #[ignore]
    fn delayed_cleanup_git_fixture() {
        assert_eq!(
            std::env::var("COCKPIT_DELAYED_CLEANUP_TEST_CHILD").as_deref(),
            Ok("1")
        );
        std::thread::sleep(std::time::Duration::from_secs(8));
    }

    #[test]
    fn ordinary_cleanup_git_proof_cannot_outlive_inherited_budget_or_start_after_expiry() {
        let current = std::env::current_exe().unwrap();
        let started = std::time::Instant::now();
        let stalled = cockpit_git::with_observation_deadline(
            started + std::time::Duration::from_millis(150),
            || {
                let mut command = Command::new(&current);
                command.env("COCKPIT_DELAYED_CLEANUP_TEST_CHILD", "1").args([
                    "--ignored",
                    "--exact",
                    "resource_lifecycle::ordinary_cleanup::effect_boundary_tests::delayed_cleanup_git_fixture",
                ]);
                cleanup_git_output(command)
            },
        );
        assert!(matches!(
            stalled,
            Err(cockpit_git::GitError::CommandTimeout { .. })
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(4));
        let expired = cockpit_git::with_observation_deadline(started, || {
            cleanup_git_output(Command::new("/fixture-must-not-start"))
        });
        assert!(matches!(
            expired,
            Err(cockpit_git::GitError::CommandTimeout { timeout_ms: 0 })
        ));
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        assert!(git_bytes(root, &["init", "-q"]).is_some());
        let rows = || {
            (0..2)
                .map(|_| GitWorktreeRecord {
                    path: Some(root.to_owned()),
                    head: None,
                    branch_ref: None,
                })
                .collect()
        };
        let snapshot = |parallel| {
            cockpit_git::with_observation_deadline(
                std::time::Instant::now() + std::time::Duration::from_secs(5),
                || observe_ordinary_worktree_locations(root, rows(), parallel).unwrap(),
            )
            .into_iter()
            .map(|(_, path, git_dir, unknown)| (path, git_dir, unknown))
            .collect::<Vec<_>>()
        };
        let serial = snapshot(false);
        assert!(
            serial
                .iter()
                .all(|(_, git_dir, unknown)| git_dir.is_some() && !unknown)
        );
        assert_eq!(snapshot(true), serial);
        let expired = cockpit_git::with_observation_deadline(started, || {
            observe_ordinary_worktree_locations(root, rows(), true).unwrap()
        });
        assert!(
            expired
                .iter()
                .all(|(_, _, git_dir, unknown)| git_dir.is_none() && *unknown)
        );
        let mut normal = Command::new(current);
        normal.arg("--list");
        assert!(cleanup_git_output(normal).unwrap().success);
    }

    #[test]
    fn ordinary_cleanup_draft_names_require_exact_decimal_and_lower_hex_components() {
        let digest = "a".repeat(64);
        assert!(is_unpublished_cleanup_draft(&format!(
            "000001.{digest}.json.receipt-tmp-1-2"
        )));
        assert!(is_unpublished_cleanup_draft(&format!(
            "000001.{digest}.tmp-1-2"
        )));
        for malformed in [
            format!("00001.{digest}.tmp-1-2"),
            format!("000001.{}.tmp-1-2", "A".repeat(64)),
            format!("000001.{}.tmp-1-2", "a".repeat(63)),
            format!("00000:.{digest}.tmp-1-2"),
            format!("00000/.{digest}.tmp-1-2"),
            format!("00000１.{digest}.tmp-1-2"),
            format!("000001.{digest}.tmp--2"),
            format!("000001.{digest}.tmp-1-"),
            format!("000001.{digest}.tmp-1-2-extra"),
            format!("000001.{digest}.json.receipt-tmp-1-notdecimal"),
        ] {
            assert!(!is_unpublished_cleanup_draft(&malformed), "{malformed}");
        }
    }

    #[test]
    fn ordinary_cleanup_effect_rechecks_authority_per_operation_without_replaying() {
        let allowed = Cell::new(true);
        let operations = Cell::new(0);
        let authority = || {
            if allowed.get() {
                Ok(())
            } else {
                Err(cleanup_hold(Path::new("."), "authority withdrawn"))
            }
        };
        let effect = || {
            operations.set(operations.get() + 1);
            true
        };
        apply_ordinary_cleanup_effect(Path::new("."), "held", true, &authority, effect)
            .expect("authorized worktree operation");
        allowed.set(false);
        let rejected =
            apply_ordinary_cleanup_effect(Path::new("."), "held", true, &authority, effect)
                .expect_err("authority is required again for the branch operation");
        assert!(rejected.to_string().contains("authority withdrawn"));
        assert_eq!(operations.get(), 1);
        allowed.set(true);
        assert!(
            apply_ordinary_cleanup_effect(Path::new("."), "held", false, &authority, effect)
                .is_err()
        );
        assert_eq!(operations.get(), 1);
        apply_ordinary_cleanup_effect(Path::new("."), "held", true, &authority, effect)
            .expect("an independent authorized effect still works");
        assert_eq!(operations.get(), 2);
    }
}
