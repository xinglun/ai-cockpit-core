use super::{
    ObserverError, atomic_json, git_text, knowledge_source_digest, observe, read_contract,
    read_json, repository_id, snapshot_digest, validate_work_item_id,
};
use cockpit_protocol::{FactOrigin, ImplementationApproach};
use std::fs;
use std::path::Path;
use std::process::Command;

pub fn generate_knowledge(root: &Path) -> Result<cockpit_knowledge::KnowledgeIndex, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let archive = root.join(".ai/work-items/archive");
    let knowledge = root.join(".ai/knowledge");
    let index_path = knowledge.join("index.json");
    let current_source_revision = git_text(&root, &["rev-parse", "--verify", "HEAD^{commit}"]);
    let clean_source_revision =
        knowledge_source_revision_if_clean(&root, current_source_revision.as_deref());
    if index_path.is_file()
        && let Ok(cached) = read_json(&index_path)
        && let Ok(index) = serde_json::from_value::<cockpit_knowledge::KnowledgeIndex>(cached)
        && !index.source_digest.is_empty()
        && index.is_structurally_valid()
    {
        if let (Some(cached_revision), Some(current_revision)) = (
            index.source_revision.as_deref(),
            current_source_revision.as_deref(),
        ) && cached_revision == current_revision
            && clean_source_revision.as_deref() == Some(current_revision)
        {
            return Ok(index);
        }
        let source_digest = knowledge_source_digest(&archive)?;
        if index.source_digest == source_digest {
            if index.source_revision != clean_source_revision {
                let mut refreshed = index;
                refreshed.source_revision = clean_source_revision.clone();
                let encoded =
                    serde_json::to_value(&refreshed).map_err(|error| ObserverError::State {
                        path: index_path.clone(),
                        message: error.to_string(),
                    })?;
                atomic_json(&index_path, &encoded)?;
                return Ok(refreshed);
            }
            return Ok(index);
        }
    }
    let source_digest = knowledge_source_digest(&archive)?;
    let mut records = Vec::new();
    for entry in fs::read_dir(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })? {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: archive.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(work_item_id) = name.strip_suffix(".archive.json") else {
            continue;
        };
        let contract_path = archive.join(format!("{work_item_id}.contract.json"));
        let contract = read_json(&contract_path)?;
        let intent = contract["intent"].as_str().unwrap_or("unknown");
        let scope = contract_scope(&contract);
        records.push(cockpit_knowledge::project_record_with_context(
            work_item_id,
            intent,
            &scope,
            "archived",
            &format!(".ai/work-items/archive/{work_item_id}.archive.json"),
        ));
    }
    let source_revision = clean_source_revision;
    let index = cockpit_knowledge::KnowledgeIndex::with_source_metadata(
        records,
        source_digest,
        source_revision,
    );
    fs::create_dir_all(&knowledge).map_err(|source| ObserverError::Read {
        path: knowledge.clone(),
        source,
    })?;
    let encoded = serde_json::to_value(&index).map_err(|error| ObserverError::State {
        path: knowledge.clone(),
        message: error.to_string(),
    })?;
    atomic_json(&knowledge.join("index.json"), &encoded)?;
    for record in &index.records {
        let record_value = serde_json::to_value(record).map_err(|error| ObserverError::State {
            path: knowledge.clone(),
            message: error.to_string(),
        })?;
        atomic_json(&root.join(&record.knowledge_path), &record_value)?;
    }
    Ok(index)
}

pub fn implementation_approach(
    root: &Path,
    work_item_id: &str,
) -> Result<ImplementationApproach, ObserverError> {
    implementation_approach_internal(root, work_item_id, true)
}

pub fn implementation_approach_read_only(
    root: &Path,
    work_item_id: &str,
) -> Result<ImplementationApproach, ObserverError> {
    implementation_approach_internal(root, work_item_id, false)
}

fn implementation_approach_internal(
    root: &Path,
    work_item_id: &str,
    persist: bool,
) -> Result<ImplementationApproach, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let observation = observe(&root, &snapshot)?;
    let snapshot_digest = snapshot_digest(&snapshot)?;
    let evidence_prefix = format!(".ai/work-items/active/{work_item_id}");
    let mut facts = vec![
        cockpit_protocol::TraceableFact {
            key: "repositoryId".into(),
            value: serde_json::Value::String(contract.repository_id.clone()),
            origin: FactOrigin::Observed,
            evidence_refs: vec![".ai/cockpit.toml".into()],
            confidence: "high".into(),
        },
        cockpit_protocol::TraceableFact {
            key: "baseRevision".into(),
            value: serde_json::Value::String(contract.base_revision.clone()),
            origin: FactOrigin::Observed,
            evidence_refs: vec!["git:HEAD".into()],
            confidence: "high".into(),
        },
        cockpit_protocol::TraceableFact {
            key: "languages".into(),
            value: serde_json::to_value(&observation.languages).map_err(|error| {
                ObserverError::State {
                    path: root.clone(),
                    message: error.to_string(),
                }
            })?,
            origin: FactOrigin::Observed,
            evidence_refs: vec!["repository-snapshot".into()],
            confidence: "high".into(),
        },
        cockpit_protocol::TraceableFact {
            key: "buildSystems".into(),
            value: serde_json::to_value(&observation.build_systems).map_err(|error| {
                ObserverError::State {
                    path: root.clone(),
                    message: error.to_string(),
                }
            })?,
            origin: FactOrigin::Observed,
            evidence_refs: vec!["repository-snapshot".into()],
            confidence: "high".into(),
        },
    ];
    let mut derivations = Vec::new();
    let contract_ref = format!("{evidence_prefix}.contract.json");
    let formal_review = "Review the Work Item's business facts: which precisely stated invariant may change, what practical consequence follows if it is violated, and whether formal verification can usefully cover important combinations missed by ordinary tests. If any fact is missing, clarify it before recording a recommendation. If the change does not affect an invariant or formal verification adds no useful coverage, continue ordinary checks without a recommendation.";
    if let Some(plan) = &contract.formal_verification {
        facts.push(cockpit_protocol::TraceableFact {
            key: "formalVerification".into(),
            value: serde_json::json!(plan),
            origin: FactOrigin::Declared,
            evidence_refs: vec![contract_ref.clone()],
            confidence: "high".into(),
        });
        use cockpit_protocol::FormalVerificationDecision::{Disabled, Enabled};
        let guidance = match &plan.decision {
            Some(Enabled) => {
                "Follow this project's existing formal verification workflow for this Work Item. Record the outcome using the existing Work Item evidence process."
            }
            Some(Disabled) => "Continue the ordinary Work Item workflow.",
            None => {
                "Consider formal verification for this Work Item and record the decision through the existing Contract amendment workflow. Continue ordinary Work Item checks."
            }
        };
        derivations.push(cockpit_protocol::TraceableDerivation {
            key: "formalVerificationGuidance".into(),
            value: serde_json::json!(guidance),
            rule: "contract.formal_verification_decision".into(),
            input_fact_keys: vec!["formalVerification".into()],
            evidence_refs: vec![contract_ref.clone()],
            confidence: "high".into(),
        });
    } else {
        facts.push(cockpit_protocol::TraceableFact {
            key: "formalVerificationDeclared".into(),
            value: serde_json::json!(false),
            origin: FactOrigin::Observed,
            evidence_refs: vec![contract_ref.clone()],
            confidence: "high".into(),
        });
    }
    if contract
        .formal_verification
        .as_ref()
        .is_none_or(|plan| plan.decision.is_none())
    {
        derivations.push(cockpit_protocol::TraceableDerivation {
            key: "formalVerificationReview".into(),
            value: serde_json::json!(formal_review),
            rule: "contract.formal_verification_review_guidance".into(),
            input_fact_keys: vec![
                if contract.formal_verification.is_some() {
                    "formalVerification"
                } else {
                    "formalVerificationDeclared"
                }
                .into(),
            ],
            evidence_refs: vec![contract_ref],
            confidence: "high".into(),
        });
    }
    facts.sort_by(|left, right| left.key.cmp(&right.key));
    if !observation.quality_commands.is_empty() {
        derivations.push(cockpit_protocol::TraceableDerivation {
            key: "verificationCapability".into(),
            value: serde_json::to_value(&observation.quality_commands).map_err(|error| {
                ObserverError::State {
                    path: root.clone(),
                    message: error.to_string(),
                }
            })?,
            rule: "observer.quality_commands_from_detected_build_system".into(),
            input_fact_keys: vec!["buildSystems".into()],
            evidence_refs: vec!["repository-snapshot".into()],
            confidence: "medium".into(),
        });
    }
    let mut unknowns = Vec::new();
    if contract.intent.is_empty() {
        unknowns.push("intent".into());
    }
    if contract.scope.is_empty() {
        unknowns.push("scope".into());
    }
    if contract.acceptance_criteria.is_empty() {
        unknowns.push("acceptanceCriteria".into());
    }
    if contract.authority.trim().is_empty() || contract.authority == "unknown" {
        unknowns.push("authority".into());
    }
    unknowns.sort();
    unknowns.dedup();
    let mut evidence_refs = vec![evidence_prefix, "repository-snapshot".into()];
    evidence_refs.sort();
    let approach = ImplementationApproach {
        schema_version: 2,
        repository_id: contract.repository_id,
        work_item_id: work_item_id.into(),
        repository_snapshot_digest: snapshot_digest,
        facts,
        derivations,
        unknowns,
        evidence_refs,
    };
    if persist {
        atomic_json(
            &root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.approach.json")),
            &serde_json::to_value(&approach).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?,
        )?;
    }
    Ok(approach)
}

pub fn generate_knowledge_v2(
    root: &Path,
) -> Result<Vec<cockpit_protocol::KnowledgeV2Record>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let digest = snapshot_digest(&snapshot)?;
    let repository_id = repository_id(&root).to_string();
    let archive = root.join(".ai/work-items/archive");
    let mut records = Vec::new();
    for entry in fs::read_dir(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })? {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: archive.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(work_item_id) = name.strip_suffix(".archive.json") else {
            continue;
        };
        let contract: serde_json::Value =
            read_json(&archive.join(format!("{work_item_id}.contract.json")))?;
        let intent = contract["intent"].as_str().unwrap_or("unknown");
        let scope = contract_scope(&contract);
        records.push(cockpit_knowledge::project_record_v2_with_context(
            &repository_id,
            work_item_id,
            intent,
            &scope,
            "archived",
            &format!(".ai/work-items/archive/{work_item_id}.archive.json"),
            digest.clone(),
        ));
    }
    records.sort_by(|left, right| left.work_item_id.cmp(&right.work_item_id));
    let path = root.join(".ai/knowledge/index.v2.json");
    atomic_json(
        &path,
        &serde_json::to_value(&records).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?,
    )?;
    Ok(records)
}

fn contract_scope(contract: &serde_json::Value) -> Vec<String> {
    contract["scope"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn knowledge_archive_is_clean(root: &Path) -> Option<bool> {
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args([
        "status",
        "--porcelain=v1",
        "--untracked-files=all",
        "--",
        ".ai/work-items/archive",
    ]);
    let status = cockpit_git::observation_output(command).ok()?;
    status
        .success
        .then(|| String::from_utf8_lossy(&status.stdout).trim().is_empty())
}

fn knowledge_source_revision_if_clean(root: &Path, revision: Option<&str>) -> Option<String> {
    match (revision, knowledge_archive_is_clean(root)) {
        (Some(revision), Some(true)) => Some(revision.to_owned()),
        _ => None,
    }
}

use cockpit_knowledge::experience::{
    ArchiveDisposition, ArchiveExperience, ArchiveExperienceQuery, ArchiveExperienceResult,
    CoverageState, ExperienceCoverage, HistoricalCoverage, MAX_EXPERIENCE_LIMIT,
    VerifiedArchiveFacts, VerifiedHistoricalRun, project,
};

const MAX_EXPERIENCE_DIRECTORY_ENTRIES: usize = 4096;
const MAX_EXPERIENCE_ARCHIVE_VALIDATIONS: usize = 100;

pub fn query_archive_experience(
    root: &Path,
    query: &ArchiveExperienceQuery,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<ArchiveExperienceResult, ObserverError> {
    let state = |message: &str| ObserverError::State {
        path: root.into(),
        message: message.into(),
    };
    if !(1..=MAX_EXPERIENCE_LIMIT).contains(&query.limit) {
        return Err(state(&format!(
            "experience limit must be between 1 and {MAX_EXPERIENCE_LIMIT}"
        )));
    }
    for id in [&query.work_item_id, &query.context_work_item_id]
        .into_iter()
        .flatten()
    {
        validate_work_item_id(id)?;
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let query_head = || git_text(&root, &["rev-parse", "--verify", "HEAD^{commit}"]);
    let observed_head = query_head();
    let repository_id = repository_id(&root).to_string();
    let archive = root.join(".ai/work-items/archive");
    let mut coverage = ExperienceCoverage {
        state: CoverageState::Complete,
        examined_count: 0,
        unavailable_count: 0,
    };
    let mut records = Vec::new();
    let read_budget = std::cell::Cell::new(32 * 1024 * 1024);
    let context_root = std::cell::OnceCell::new();
    let read_context = || -> Result<Option<super::CanonicalContractDocument>, ObserverError> {
        query
            .context_work_item_id
            .as_deref()
            .map(|id| {
                read_experience_context(
                    &root,
                    &repository_id,
                    id,
                    &read_budget,
                    runtime,
                    &context_root,
                )
            })
            .transpose()
    };
    let context = match read_context() {
        Ok(context) => context,
        Err(_) => {
            coverage.state = CoverageState::Partial;
            coverage.unavailable_count = 1;
            return Ok(ArchiveExperienceResult {
                schema_version: 1,
                repository_id,
                query_head: observed_head,
                context_work_item_id: query.context_work_item_id.clone(),
                context_contract_digest: None,
                coverage,
                records,
            });
        }
    };
    match experience_candidates(&root, &archive, query.work_item_id.as_deref()) {
        Ok(Some(ids)) => {
            for id in ids {
                if coverage.examined_count == MAX_EXPERIENCE_ARCHIVE_VALIDATIONS
                    || records.len() == query.limit
                {
                    coverage.state = CoverageState::Partial;
                    break;
                }
                coverage.examined_count += 1;
                let item = super::lifecycle_lock_guard::with_nonblocking_committed_reads(|| {
                    super::lifecycle_lock_guard::read_committed(&root, &id, |root| {
                        project_verified_archive(
                            root,
                            &id,
                            context.as_ref().map(|context| &context.contract),
                            &read_budget,
                        )
                    })
                });
                match item {
                    Ok(Some(record)) => records.push(record),
                    Ok(None) => {}
                    Err(_) => {
                        coverage.state = CoverageState::Partial;
                        coverage.unavailable_count += 1;
                    }
                }
            }
        }
        Ok(None) | Err(()) => coverage.state = CoverageState::Partial,
    }
    let mut context_contract_digest = context.map(|context| context.digest);
    let context_changed = context_contract_digest.as_ref().is_some_and(|digest| {
        !read_context()
            .ok()
            .flatten()
            .is_some_and(|current| current.digest == *digest)
    });
    if query_head() != observed_head || context_changed {
        coverage.state = CoverageState::Partial;
        records.clear();
        context_contract_digest = None;
    }
    Ok(ArchiveExperienceResult {
        schema_version: 1,
        repository_id,
        query_head: observed_head,
        context_work_item_id: query.context_work_item_id.clone(),
        context_contract_digest,
        coverage,
        records,
    })
}

const MAX_CONTEXT_SCOPE_PATTERNS: usize = 64;
const MAX_CONTEXT_SCOPE_PATTERN_BYTES: usize = 512;

fn bounded_scope(included: &[String], excluded: &[String]) -> bool {
    !included.is_empty()
        && included.len() + excluded.len() <= MAX_CONTEXT_SCOPE_PATTERNS
        && included
            .iter()
            .chain(excluded)
            .all(|path| path.len() <= MAX_CONTEXT_SCOPE_PATTERN_BYTES)
}

fn read_experience_context(
    root: &Path,
    repository_id: &str,
    id: &str,
    budget: &std::cell::Cell<u64>,
    runtime: &cockpit_protocol::RuntimeContext,
    context_root: &std::cell::OnceCell<super::legacy_closeout_source::PinnedRoot>,
) -> Result<super::CanonicalContractDocument, ObserverError> {
    super::lifecycle_lock_guard::with_nonblocking_committed_reads(|| {
        super::lifecycle_lock_guard::read_committed(root, id, |committed_root| {
            let path = committed_root
                .join(".ai/work-items/active")
                .join(format!("{id}.contract.json"));
            if committed_root != root {
                return Err(ObserverError::State {
                    path,
                    message: "experience context repository identity changed".into(),
                });
            }
            let pinned = if let Some(pinned) = context_root.get() {
                pinned.require_current()?;
                pinned
            } else {
                let opened = super::legacy_closeout_source::PinnedRoot::open(committed_root)?;
                context_root.get_or_init(|| opened)
            };
            let bytes = read_experience_artifact(committed_root, pinned, &path, budget)?;
            let context = super::parse_contract_document(&bytes, &path)?;
            pinned.require_current()?;
            let contract = &context.contract;
            if contract.work_item_id != id
                || contract.repository_id != repository_id
                || !bounded_scope(&contract.scope, &contract.out_of_scope)
            {
                return Err(ObserverError::State {
                    path,
                    message: "active experience context is not bound or exceeds the scope budget"
                        .into(),
                });
            }
            super::require_contract_amendment_policy_review(root, id, &path, runtime)?;
            let summary_path = root
                .join(".ai/work-items/active")
                .join(format!("{id}.summary.json"));
            let summary = read_experience_artifact(committed_root, pinned, &summary_path, budget)?;
            let invalid = |message: &str| ObserverError::State {
                path: summary_path.clone(),
                message: message.into(),
            };
            super::reject_duplicate_json_keys(&summary).map_err(|error| invalid(&error))?;
            let summary: serde_json::Value =
                serde_json::from_slice(&summary).map_err(|error| invalid(&error.to_string()))?;
            pinned.require_current()?;
            if !summary.is_object() || summary["preflightState"] == "red" {
                return Err(invalid(
                    "active experience context has no usable current scope",
                ));
            }
            Ok(context)
        })
    })
}

fn effective_scopes_overlap(
    current: &cockpit_protocol::Contract,
    archived: &super::VerifiedArchiveArtifacts,
) -> super::ScopeRelation {
    use super::ScopeRelation::{Disjoint, Overlap, Unknown};
    if !bounded_scope(&archived.archived_scope, &archived.archived_out_of_scope) {
        return Unknown;
    }
    let exclusions = current
        .out_of_scope
        .iter()
        .chain(&archived.archived_out_of_scope);
    let mut unknown = false;
    for left in &current.scope {
        for right in &archived.archived_scope {
            if super::scope_pattern_relation(left, right) == Disjoint {
                continue;
            }
            let left_raw = left.trim().replace('\\', "/");
            let right_raw = right.trim().replace('\\', "/");
            if super::scope_pattern_is_unsafe(&left_raw)
                || super::scope_pattern_is_unsafe(&right_raw)
            {
                unknown = true;
                continue;
            }
            let left = super::normalized_scope_pattern(&left_raw);
            let right = super::normalized_scope_pattern(&right_raw);
            let literal =
                |pattern: &str| !pattern.is_empty() && !super::scope_pattern_has_glob(pattern);
            match if left == "**" || right == "**" || left.is_empty() || right.is_empty() {
                Unknown
            } else if literal(&left) || literal(&right) {
                let (path, other) = if literal(&left) {
                    (&left, &right)
                } else {
                    (&right, &left)
                };
                match super::scope_pattern_matches_path(other, path) {
                    Some(false) => Disjoint,
                    Some(true) => {
                        let values = exclusions
                            .clone()
                            .map(|pattern| super::scope_pattern_matches_path(pattern, path))
                            .collect::<Vec<_>>();
                        if values.contains(&Some(true)) {
                            Disjoint
                        } else if values.contains(&None) {
                            Unknown
                        } else {
                            Overlap
                        }
                    }
                    None => Unknown,
                }
            } else if super::simple_scope_prefix(&left).is_some()
                && super::simple_scope_prefix(&right).is_some()
            {
                let intersection = if left.len() >= right.len() {
                    &left
                } else {
                    &right
                };
                let prefix = super::simple_scope_prefix(intersection).unwrap_or("");
                let covered = exclusions.clone().any(|pattern| {
                    let raw = pattern.trim().replace('\\', "/");
                    !super::scope_pattern_is_unsafe(&raw)
                        && super::simple_scope_prefix(&super::normalized_scope_pattern(&raw))
                            .is_some()
                        && super::scope_pattern_matches_path(pattern, prefix) == Some(true)
                });
                if covered {
                    Disjoint
                } else if exclusions
                    .clone()
                    .all(|pattern| super::scope_pattern_relation(pattern, intersection) == Disjoint)
                {
                    Overlap
                } else {
                    Unknown
                }
            } else {
                Unknown
            } {
                Overlap => return Overlap,
                Unknown => unknown = true,
                Disjoint => {}
            }
        }
    }
    if unknown { Unknown } else { Disjoint }
}

fn experience_candidates(
    root: &Path,
    archive: &Path,
    id: Option<&str>,
) -> Result<Option<Vec<String>>, ()> {
    for path in [
        root.join(".ai"),
        root.join(".ai/work-items"),
        archive.to_path_buf(),
    ] {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_dir() => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Some(Vec::new()));
            }
            _ => return Err(()),
        }
    }
    if let Some(id) = id {
        return match fs::symlink_metadata(archive.join(format!("{id}.archive.json"))) {
            Ok(_) => Ok(Some(vec![id.into()])),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Some(Vec::new())),
            Err(_) => Err(()),
        };
    }
    let mut ids = Vec::new();
    for (position, entry) in fs::read_dir(archive).map_err(|_| ())?.enumerate() {
        if position == MAX_EXPERIENCE_DIRECTORY_ENTRIES {
            return Ok(None);
        }
        let name = entry.map_err(|_| ())?.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|name| name.strip_suffix(".archive.json"))
            && validate_work_item_id(id).is_ok()
        {
            ids.push(id.to_owned());
        }
    }
    ids.sort_unstable();
    Ok(Some(ids))
}

fn project_verified_archive(
    root: &Path,
    id: &str,
    context: Option<&cockpit_protocol::Contract>,
    budget: &std::cell::Cell<u64>,
) -> Result<Option<ArchiveExperience>, ObserverError> {
    let path = root
        .join(".ai/work-items/archive")
        .join(format!("{id}.archive.json"));
    let invalid = |message: &str| ObserverError::State {
        path: path.clone(),
        message: message.into(),
    };
    let pinned = super::legacy_closeout_source::PinnedRoot::open(root)?;
    let read = |path: &Path| read_experience_artifact(root, &pinned, path, budget);
    let bytes = read(&path)?;
    super::reject_duplicate_json_keys(&bytes).map_err(|message| invalid(&message))?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| invalid(&error.to_string()))?;
    let verified = super::verify_archive_manifest_with_reader(
        root,
        id,
        &manifest,
        None,
        super::ArchiveTaskOutcomeValidationContext::KnowledgeRead,
        &mut || {},
        &read,
    )?;
    pinned.require_current()?;
    if verified.archive_manifest_digest != cockpit_core::Digest::sha256_bytes(&bytes) {
        return Err(invalid("archive changed during Knowledge observation"));
    }
    if let Some(context) = context {
        match effective_scopes_overlap(context, &verified) {
            super::ScopeRelation::Disjoint => return Ok(None),
            super::ScopeRelation::Unknown => {
                return Err(invalid(
                    "effective experience scope overlap could not be proven",
                ));
            }
            super::ScopeRelation::Overlap => {}
        }
    }
    let disposition = match manifest["state"].as_str() {
        Some("archived") => ArchiveDisposition::Archived,
        Some("superseded") => ArchiveDisposition::Superseded,
        Some("retired") => ArchiveDisposition::Retired,
        Some("replaced") => ArchiveDisposition::Replaced,
        _ => return Err(invalid("invalid archive disposition")),
    };
    let historical_run = if disposition == ArchiveDisposition::Archived {
        verified_historical_run(&verified, &repository_id(root).to_string(), id)
    } else {
        None
    };
    Ok(Some(project(VerifiedArchiveFacts {
        work_item_id: id.into(),
        disposition,
        manifest_digest: verified.archive_manifest_digest,
        historical_run,
    })))
}

fn read_experience_artifact(
    root: &Path,
    pinned: &super::legacy_closeout_source::PinnedRoot,
    path: &Path,
    budget: &std::cell::Cell<u64>,
) -> Result<Vec<u8>, ObserverError> {
    use std::path::Component;
    let invalid = || ObserverError::State {
        path: path.into(),
        message: "experience source path or input budget is invalid".into(),
    };
    let remaining = budget.get();
    if remaining == 0 {
        return Err(invalid());
    }
    let mut parts = path
        .strip_prefix(root)
        .map_err(|_| invalid())?
        .components()
        .peekable();
    if parts.peek() != Some(&Component::Normal(std::ffi::OsStr::new(".ai"))) {
        return Err(invalid());
    }
    let mut parent = pinned.directory()?;
    let mut display = root.to_path_buf();
    loop {
        let Some(Component::Normal(part)) = parts.next() else {
            return Err(invalid());
        };
        let part = part.to_str().ok_or_else(invalid)?;
        display.push(part);
        if parts.peek().is_none() {
            let bytes = super::legacy_closeout_source::read_regular_cap_bounded(
                &parent,
                part,
                &display,
                remaining.min(4 * 1024 * 1024),
            )?;
            budget.set(remaining - bytes.len() as u64);
            return Ok(bytes);
        }
        parent =
            super::evidence_store::open_cap_directory_nofollow_strict(&parent, part, &display)?;
    }
}

fn verified_historical_run(
    verified: &super::VerifiedArchiveArtifacts,
    repo: &str,
    id: &str,
) -> Option<VerifiedHistoricalRun> {
    let bytes = verified.verification_evidence_bytes.as_deref()?;
    super::reject_duplicate_json_keys(bytes).ok()?;
    let original: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let evidence_digest = cockpit_protocol::digest_json(&original).ok()?;
    let receipt_digest = cockpit_protocol::digest_json(original.get("receipt")?).ok()?;
    let evidence: super::VerificationEvidenceV2 = serde_json::from_value(original).ok()?;
    let receipt = evidence.receipt.as_ref()?;
    let plan = receipt.plan_receipt.as_ref()?;
    let snapshot = evidence.repository_snapshot_digest.to_string();
    if evidence.protocol_version != 1
        || evidence.evidence_schema_version != 2
        || evidence.repository_id != repo
        || evidence.work_item_id != id
        || evidence.contract_digest.as_ref() != Some(&verified.archived_contract_digest)
        || !evidence.passed
        || !receipt.passed
        || receipt.results.is_empty()
        || receipt.work_item_id.as_deref() != Some(id)
        || receipt.repository_id.as_deref() != Some(repo)
        || receipt.runtime_version.as_deref() != Some(evidence.runtime_version.as_str())
        || receipt.runtime_digest.as_deref() != Some(evidence.runtime_digest.to_string().as_str())
        || receipt_digest != evidence.receipt_digest
        || verified.archived_outcome["evidenceDigest"].as_str()
            != Some(evidence_digest.to_string().as_str())
        || plan.repository_snapshot_digest.as_deref() != Some(snapshot.as_str())
    {
        return None;
    }
    let coverage = if plan.coverage_manifest.is_some() {
        if !super::validate_execution_boundary_receipt(receipt) {
            return None;
        }
        HistoricalCoverage::ValidatedCoverageManifest
    } else {
        use std::collections::BTreeSet;
        let result_ids = receipt
            .results
            .iter()
            .map(|result| &result.node_id)
            .collect::<BTreeSet<_>>();
        let executed_ids = receipt
            .execution_records
            .iter()
            .map(|record| &record.node_id)
            .collect::<BTreeSet<_>>();
        if result_ids.len() != receipt.nodes_planned
            || result_ids.len() != receipt.results.len()
            || executed_ids.len() != receipt.execution_records.len()
            || result_ids != executed_ids
            || !plan.reused_nodes.is_empty()
            || plan.executed_nodes.iter().collect::<BTreeSet<_>>() != result_ids
            || receipt
                .results
                .iter()
                .any(|node| !node.passed || node.reused || node.timed_out)
            || receipt.execution_records.iter().any(|node| {
                !node.spawned
                    || !node.passed
                    || node.timed_out
                    || node.exit_code != Some(0)
                    || node.cleanup_uncertainty.is_some()
                    || node.command_digest.parse::<cockpit_core::Digest>().is_err()
            })
        {
            return None;
        }
        HistoricalCoverage::RecordedExecutionOnly
    };
    Some(VerifiedHistoricalRun {
        coverage,
        receipt_digest: cockpit_core::Digest::sha256_bytes(bytes),
        source_snapshot_digest: evidence.repository_snapshot_digest,
    })
}

#[cfg(test)]
mod scoped_knowledge_observation_tests {
    use super::*;

    #[test]
    fn expired_knowledge_observation_cannot_attest_clean_archive() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let init = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(init.success());
        assert_eq!(knowledge_archive_is_clean(&root), Some(true));
        cockpit_git::with_observation_deadline(
            std::time::Instant::now() + std::time::Duration::from_secs(5),
            || assert_eq!(knowledge_archive_is_clean(&root), Some(true)),
        );
        cockpit_git::with_observation_deadline(std::time::Instant::now(), || {
            assert_eq!(knowledge_archive_is_clean(&root), None);
        });
    }
}
