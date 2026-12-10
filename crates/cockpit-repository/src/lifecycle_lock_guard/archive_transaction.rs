#[cfg(test)]
mod tests;

mod observation;
pub(crate) use observation::observe_withdrawn_committed_cleanup;
mod settlement;
pub use settlement::settle_protected_archive_journal;
pub(crate) const ARCHIVE_PUBLICATION_AUTHORITY_FIELD: &str = "archivePublicationAuthority";
mod terminal_observation;
pub(crate) use terminal_observation::observe_terminal_archive;

use super::*;
use serde::{Deserialize, Serialize};

#[path = "../repository_facade/archive_recovery_rule.rs"]
mod rule;
use rule::{ArtifactAction, Original, Presence, Publication};

const LIMIT: u64 = 4 * MAX_EXTERNAL_EVIDENCE_BYTES as u64;

pub(crate) struct ArchiveItem<'a> {
    pub name: &'a str,
    pub active_bytes: Option<&'a [u8]>,
    pub archive_bytes: &'a [u8],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryItem {
    name: String,
    active: Option<Digest>,
    archived: Digest,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u8,
    repository: String,
    work_item: String,
    lock: [u64; 2],
    directories: [[u64; 2]; 3],
    inventory: Vec<InventoryItem>,
    manifest: Digest,
    receipt: Option<Digest>,
}

struct Area {
    directory: Dir,
    path: PathBuf,
}

impl Area {
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, ObserverError> {
        let path = self.path.join(name);
        match legacy_closeout_source::read_regular_cap_bounded(&self.directory, name, &path, LIMIT)
        {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn present(&self, name: &str, expected: Option<&Digest>) -> Result<Presence, ObserverError> {
        Ok(match self.read(name)? {
            None => Presence::Missing,
            Some(bytes) if expected == Some(&Digest::sha256_bytes(&bytes)) => Presence::Exact,
            Some(_) => Presence::Different,
        })
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), ObserverError> {
        if bytes.len() as u64 > LIMIT {
            return Err(fault(
                &self.path.join(name),
                "archive transaction entry exceeds budget",
            ));
        }
        evidence_store::write_cap_immutable(&self.directory, name, &self.path.join(name), bytes)?;
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), ObserverError> {
        let path = self.path.join(name);
        self.directory
            .remove_file(name)
            .map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
        evidence_store::sync_cap_directory(&self.directory, &path)
    }

    fn identity(&self) -> Result<[u64; 2], ObserverError> {
        legacy_closeout_source::directory_identity(&self.path, &self.directory)
    }
}

#[cfg(test)]
thread_local! {
    static PROCESS_CUT: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

fn process_cut(_stage: &str) {
    #[cfg(test)]
    if PROCESS_CUT.with_borrow(|stage| stage.as_deref() == Some(_stage)) {
        std::process::exit(87);
    }
}

fn fault(path: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

fn artifact_name(name: &str, wi: &str) -> bool {
    if name.len() > 255 || name.contains(['/', '\\', ':', '\0']) {
        return false;
    }
    let Some(rest) = name.strip_prefix(wi) else {
        return false;
    };
    matches!(
        rest,
        ".contract.json"
            | ".summary.json"
            | ".outcome.json"
            | ".approach.json"
            | ".intelligence.json"
            | ".events.jsonl"
            | ".task-report.json"
            | ".task-report.md"
    ) || active_artifact_variant_name(name).is_some_and(|(owner, _)| owner == wi)
}

struct Areas {
    active: Area,
    archive: Area,
    decisions: Area,
}

impl Areas {
    fn open(subject: &LockedSubject) -> Result<Self, ObserverError> {
        let mut path = subject.root.join(".ai");
        let root = subject.pinned_root.directory()?;
        let ai = open_cap_directory_nofollow_strict(&root, ".ai", &path)?;
        let decisions_path = path.join("decisions");
        let decisions = open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path)?;
        path.push("work-items");
        let wi = open_cap_directory_nofollow_strict(&ai, "work-items", &path)?;
        let area = |name| {
            let path = path.join(name);
            let directory = open_cap_directory_nofollow_strict(&wi, name, &path)?;
            Ok::<_, ObserverError>(Area { directory, path })
        };
        Ok(Self {
            active: area("active")?,
            archive: area("archive")?,
            decisions: Area {
                directory: decisions,
                path: decisions_path,
            },
        })
    }

    fn identities(&self) -> Result<[[u64; 2]; 3], ObserverError> {
        Ok([
            self.active.identity()?,
            self.archive.identity()?,
            self.decisions.identity()?,
        ])
    }
}

fn validate_manifest_binding(
    subject: &LockedSubject,
    path: &Path,
    bytes: &[u8],
    plan: &Plan,
) -> Result<serde_json::Value, ObserverError> {
    let manifest = parse_governance_json(path, bytes)?;
    let fail = || {
        fault(
            path,
            "archive manifest does not bind the exact planned inventory",
        )
    };
    let files = manifest["files"].as_object().ok_or_else(fail)?;
    let state_is_valid = match (manifest["state"].as_str(), plan.receipt.is_some()) {
        (Some("archived" | "superseded"), false) | (Some("retired" | "replaced"), true) => true,
        _ => false,
    };
    if manifest["workItemId"].as_str() != Some(subject.work_item_id.as_str())
        || !state_is_valid
        || files.len() != plan.inventory.len() * 2
    {
        return Err(fail());
    }
    let mut found = BTreeSet::new();
    for (key, value) in files {
        let Some(role) = key.strip_suffix("Path") else {
            continue;
        };
        let name = value
            .as_str()
            .and_then(|value| value.strip_prefix(".ai/work-items/archive/"))
            .ok_or_else(fail)?;
        let candidate = plan
            .inventory
            .iter()
            .find(|item| item.name == name)
            .ok_or_else(fail)?;
        if !found.insert(name)
            || files
                .get(&format!("{role}Digest"))
                .and_then(serde_json::Value::as_str)
                != Some(candidate.archived.to_string().as_str())
        {
            return Err(fail());
        }
    }
    if found.len() != plan.inventory.len() {
        return Err(fail());
    }
    Ok(manifest)
}

fn records(subject: &LockedSubject, create: bool) -> Result<Option<Area>, ObserverError> {
    let owner = subject.root.join(".ai/locks");
    let locks = &subject.verification.directory;
    if create {
        let (directory, path) = private_records(&subject.root, locks, &owner)?;
        return Ok(Some(Area { directory, path }));
    }
    let path = owner.join(PRIVATE_RECORDS);
    Ok(
        evidence_store::open_optional_cap_directory_nofollow(locks, PRIVATE_RECORDS, &path)?
            .map(|directory| Area { directory, path }),
    )
}

fn names(subject: &LockedSubject) -> (String, String, String) {
    let wi = &subject.work_item_id;
    (
        format!(".{wi}.archive-publication.json"),
        format!("{wi}.archive.json"),
        format!("{wi}.retirement.json"),
    )
}

pub(crate) struct CommittedArchive {
    pub manifest: Vec<u8>,
    pub receipt: Option<Vec<u8>>,
}

pub(crate) struct BoundArchive<'a> {
    pub manifest: &'a serde_json::Value,
    pub manifest_digest: &'a Digest,
    pub receipt: Option<&'a [u8]>,
}

fn validate_plan_inventory(
    subject: &LockedSubject,
    areas: &Areas,
    plan_path: &Path,
    plan: &Plan,
    retirement: bool,
) -> Result<(), ObserverError> {
    let mut unique = BTreeSet::new();
    if !(plan.version == 1
        && plan.repository == subject.repository_id
        && plan.work_item == subject.work_item_id
        && plan.lock == subject.lock_identity
        && plan.receipt.is_some() == retirement
        && plan.directories == areas.identities()?
        && plan
            .inventory
            .iter()
            .all(|item| artifact_name(&item.name, &plan.work_item) && unique.insert(&item.name))
        && unique.contains(&format!("{}.contract.json", plan.work_item))
        && unique.contains(&format!("{}.summary.json", plan.work_item)))
    {
        return Err(fault(
            plan_path,
            "archive transaction has a different subject or artifact inventory",
        ));
    }
    Ok(())
}

pub(crate) fn recover(
    guard: &LifecycleLockGuard,
    retirement: bool,
    authenticate: impl FnOnce(&CommittedArchive) -> Result<(), ObserverError>,
    verify_bound: impl FnOnce(BoundArchive<'_>) -> Result<(), ObserverError>,
) -> Result<Option<CommittedArchive>, ObserverError> {
    let subject = &guard.0;
    subject.require_subject(&subject.root, &subject.work_item_id)?;
    let (plan_name, manifest_name, receipt_name) = names(subject);
    let Some(records) = records(subject, false)? else {
        return Ok(None);
    };
    let Some(plan_bytes) = records.read(&plan_name)? else {
        return Ok(None);
    };
    let plan_path = records.path.join(&plan_name);
    let plan: Plan = serde_json::from_value(parse_governance_json(&plan_path, &plan_bytes)?)
        .map_err(|error| fault(&plan_path, &error.to_string()))?;
    let areas = Areas::open(subject)?;
    validate_plan_inventory(subject, &areas, &plan_path, &plan, retirement)?;
    let terminal = rule::publication(
        areas
            .archive
            .present(&manifest_name, Some(&plan.manifest))?,
        plan.receipt
            .as_ref()
            .map(|digest| areas.decisions.present(&receipt_name, Some(digest)))
            .transpose()?,
    );
    if terminal == Publication::Hold {
        return Err(fault(
            &plan_path,
            "archive terminal records do not match the pending transaction",
        ));
    }
    let determine = |item: &InventoryItem| -> Result<_, ObserverError> {
        Ok(rule::artifact_action(
            terminal,
            match item.active.as_ref() {
                Some(original) if original == &item.archived => Original::SameBytes,
                Some(_) => Original::Retained,
                None => Original::Generated,
            },
            areas.active.present(&item.name, item.active.as_ref())?,
            areas.archive.present(&item.name, Some(&item.archived))?,
        ))
    };
    let actions = plan
        .inventory
        .iter()
        .map(determine)
        .collect::<Result<Vec<_>, _>>()?;
    if actions.iter().any(|action| {
        matches!(
            action,
            ArtifactAction::Hold | ArtifactAction::RestoreOriginal
        )
    }) {
        return Err(fault(
            &plan_path,
            "archive transaction contents changed; original records were preserved",
        ));
    }
    let terminal_bytes = if terminal == Publication::Committed {
        let manifest = areas
            .archive
            .read(&manifest_name)?
            .filter(|bytes| Digest::sha256_bytes(bytes) == plan.manifest)
            .ok_or_else(|| fault(&plan_path, "committed archive manifest changed"))?;
        let receipt = match &plan.receipt {
            Some(expected) => Some(
                areas
                    .decisions
                    .read(&receipt_name)?
                    .filter(|bytes| &Digest::sha256_bytes(bytes) == expected)
                    .ok_or_else(|| fault(&plan_path, "committed retirement receipt changed"))?,
            ),
            None => None,
        };
        Some(CommittedArchive { manifest, receipt })
    } else {
        if terminal == Publication::PartialTerminal {
            subject.require_subject(&subject.root, &subject.work_item_id)?;
            areas.archive.remove(&manifest_name)?;
        }
        None
    };
    let committed = terminal_bytes.as_ref();
    if let Some(committed) = committed {
        authenticate(committed)?;
        let manifest = validate_manifest_binding(
            subject,
            &areas.archive.path.join(&manifest_name),
            &committed.manifest,
            &plan,
        )?;
        verify_bound(BoundArchive {
            manifest: &manifest,
            manifest_digest: &plan.manifest,
            receipt: committed.receipt.as_deref(),
        })?;
    }
    for (item, action) in plan.inventory.iter().zip(actions) {
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        if determine(item)? != action {
            return Err(fault(
                &plan_path,
                "archive transaction changed during recovery",
            ));
        }
        match action {
            ArtifactAction::RemoveStagedTarget => areas.archive.remove(&item.name)?,
            ArtifactAction::RemoveActiveDuplicate => {
                areas.active.remove(&item.name)?;
                process_cut("active-removed");
            }
            ArtifactAction::Keep => (),
            ArtifactAction::Hold | ArtifactAction::RestoreOriginal => unreachable!(),
        }
    }
    process_cut("clear-pending");
    records.remove(&plan_name)?;
    process_cut("reply-lost-after-unlink");
    Ok(terminal_bytes)
}

pub(crate) fn publish(
    guard: &LifecycleLockGuard,
    items: &[ArchiveItem<'_>],
    manifest_bytes: &[u8],
    retirement_bytes: Option<&[u8]>,
    verify_install: impl FnOnce() -> Result<(), ObserverError>,
    verify_bound: impl FnOnce(BoundArchive<'_>) -> Result<(), ObserverError>,
) -> Result<(), ObserverError> {
    let subject = &guard.0;
    subject.require_subject(&subject.root, &subject.work_item_id)?;
    let (plan_name, manifest_name, receipt_name) = names(subject);
    let areas = Areas::open(subject)?;
    let plan = Plan {
        version: 1,
        repository: subject.repository_id.clone(),
        work_item: subject.work_item_id.clone(),
        lock: subject.lock_identity,
        directories: areas.identities()?,
        inventory: items
            .iter()
            .map(|item| InventoryItem {
                name: item.name.into(),
                active: item.active_bytes.map(Digest::sha256_bytes),
                archived: Digest::sha256_bytes(item.archive_bytes),
            })
            .collect(),
        manifest: Digest::sha256_bytes(manifest_bytes),
        receipt: retirement_bytes.map(Digest::sha256_bytes),
    };
    validate_manifest_binding(
        subject,
        &areas.archive.path.join(&manifest_name),
        manifest_bytes,
        &plan,
    )?;
    let mut unique = BTreeSet::new();
    for item in &plan.inventory {
        if !artifact_name(&item.name, &plan.work_item)
            || !unique.insert(&item.name)
            || areas.active.present(&item.name, item.active.as_ref())?
                != if item.active.is_some() {
                    Presence::Exact
                } else {
                    Presence::Missing
                }
            || areas.archive.present(&item.name, None)? != Presence::Missing
        {
            return Err(fault(
                &areas.archive.path,
                "archive transaction has mismatched original or destination",
            ));
        }
    }
    if areas.archive.present(&manifest_name, None)? != Presence::Missing
        || (retirement_bytes.is_some()
            && areas.decisions.present(&receipt_name, None)? != Presence::Missing)
    {
        return Err(fault(
            &areas.archive.path,
            "archive terminal record already exists",
        ));
    }
    let records = records(subject, true)?.expect("create opens transaction directory");
    let path = records.path.join(&plan_name);
    if records.read(&plan_name)?.is_some() {
        return Err(fault(&path, "archive transaction requires recovery first"));
    }
    let bytes = serde_json::to_vec(&plan).map_err(|error| fault(&path, &error.to_string()))?;
    records.put(&plan_name, &bytes)?;
    process_cut("intent");
    for item in items {
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        areas.archive.put(item.name, item.archive_bytes)?;
        process_cut("artifact");
    }
    verify_install()?;
    subject.require_subject(&subject.root, &subject.work_item_id)?;
    areas.archive.put(&manifest_name, manifest_bytes)?;
    process_cut("manifest");
    if let Some(bytes) = retirement_bytes {
        areas.decisions.put(&receipt_name, bytes)?;
        process_cut("receipt");
    }
    recover(guard, retirement_bytes.is_some(), |_| Ok(()), verify_bound)?.ok_or_else(|| {
        fault(
            &path,
            "archive transaction did not reach its committed state",
        )
    })?;
    Ok(())
}
