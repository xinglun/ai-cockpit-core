mod binding;
pub mod local_history;
mod local_lifecycle;

pub use binding::{BindingError, Bindings};

use cockpit_verification::parity_inputs::{
    governance_short_work_item_id, pending_parity_rows, validate_pending_parity_row,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::ErrorKind,
    path::Path,
};

pub const REGISTRY: &str = "docs/reference/pending-parity-registry.json";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Registry {
    schema_version: u32,
    entries: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub work_item_id: String,
    pub provider: String,
    pub pull_request: PullRequest,
    #[serde(rename = "baseRevision")]
    pub base_revision: Value,
    #[serde(rename = "createdAt")]
    pub created_at: Value,
    #[serde(rename = "expectedRecords")]
    pub expected_records: Value,
    #[serde(rename = "headRevision")]
    pub head_revision: Value,
    #[serde(rename = "parityRows")]
    pub parity_rows: Value,
    #[serde(rename = "registryBaseRevision")]
    pub registry_base_revision: Value,
    #[serde(rename = "repositoryId")]
    pub repository_id: Value,
    #[serde(rename = "state")]
    pub state: Value,
}

#[derive(Clone, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
}

struct RegistrySnapshot {
    entries: Vec<Entry>,
    bytes: Vec<u8>,
}

pub fn read_registry(root: &Path) -> Result<Vec<Entry>, String> {
    load_registry(root, false).map(|snapshot| snapshot.entries)
}

fn load_registry(root: &Path, observe_legacy_version: bool) -> Result<RegistrySnapshot, String> {
    let path = root.join(REGISTRY);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(RegistrySnapshot {
                entries: Vec::new(),
                bytes: Vec::new(),
            });
        }
        Err(error) => return Err(format!("inspect registry: {error}")),
    };
    if !metadata.is_file()
        || !root
            .canonicalize()
            .ok()
            .zip(path.canonicalize().ok())
            .is_some_and(|(root, path)| path.starts_with(root))
    {
        return Err("pending parity registry must be a regular repository file".into());
    }
    let bytes = fs::read(path).map_err(|error| format!("read registry: {error}"))?;
    crate::reject_duplicate_json_keys(&bytes)?;
    let decoded = serde_json::from_slice(&bytes).or_else(|error| {
        if observe_legacy_version
            && let Ok(mut value) = serde_json::from_slice::<Value>(&bytes)
            && legacy_version_one(&value["schemaVersion"])
        {
            value["schemaVersion"] = json!(1);
            return serde_json::from_value(value);
        }
        Err(error)
    });
    let registry: Registry = decoded.map_err(|error| format!("decode registry fields: {error}"))?;
    if registry.schema_version != 1 {
        return Err("unsupported registry schema version".into());
    }

    let mut work_items = HashSet::new();
    let mut pull_requests = HashSet::new();
    for entry in &registry.entries {
        if !valid_work_item(&entry.work_item_id)
            || entry.provider != "github"
            || !entry.pull_request.valid_url()
        {
            return Err(format!(
                "invalid pending parity identity for {}",
                entry.work_item_id
            ));
        }
        if !work_items.insert(entry.work_item_id.clone())
            || !pull_requests.insert(entry.pull_request.clone())
        {
            return Err("duplicate pending parity identity".into());
        }
    }
    Ok(RegistrySnapshot {
        entries: registry.entries,
        bytes,
    })
}

pub(crate) fn proves_plain_archived_close(root: &Path, id: &str, repository_id: &str) -> bool {
    local_lifecycle::proves_plain_archived_close(root, id, repository_id)
}

pub(crate) fn proves_plain_archived_open(root: &Path, id: &str, repository_id: &str) -> bool {
    local_lifecycle::proves_plain_archived_open(root, id, repository_id)
}

pub(crate) fn local_observation_supported() -> bool {
    local_lifecycle::is_local()
}

pub(crate) struct HostedPendingReview {
    pub(crate) work_item_id: String,
    pub(crate) base_branch: String,
    pub(crate) head_branch: String,
    pub(crate) pull_request: PullRequest,
    pub(crate) source: String,
}

pub(crate) fn proves_hosted_unmerged_finalization(
    root: &Path,
    review: &HostedPendingReview,
) -> bool {
    binding::proves_hosted_unmerged_finalization(root, review)
}

pub(crate) fn proves_local_unfinalized_checkout(
    root: &Path,
    id: &str,
    context: &cockpit_protocol::ResourceFinalizationContext,
    base: &str,
) -> bool {
    local_history::proves_local_unfinalized_checkout(root, id, context, base)
}

pub(crate) fn proves_local_unmerged_finalization(root: &Path, id: &str) -> bool {
    binding::proves_local_unmerged_finalization(root, id)
}

pub(crate) fn verified_unmerged_head(root: &Path, id: &str, base_branch: &str) -> Option<String> {
    binding::verified_unmerged_head(root, id, base_branch)
}

pub(crate) fn governance(
    root: &Path,
    archive_registration: impl Fn(&str) -> Option<bool>,
    ordinary_archives: Option<&BTreeSet<String>>,
    hosted: Option<&HostedPendingReview>,
) -> Value {
    let Ok(root) = root.canonicalize() else {
        return json!({"state": "invalid"});
    };
    match load_registry(&root, true) {
        Ok(snapshot) => {
            let mut checkout = None;
            let local = local_observation_supported();
            let mut ordinary = BTreeMap::new();
            let mut verified_hosted = None;
            let reviewed_heads = snapshot
                .entries
                .iter()
                .filter_map(|entry| entry.head_revision.as_str())
                .filter(|revision| binding::full_revision(revision))
                .map(str::to_owned)
                .collect::<HashSet<_>>();

            let entries = snapshot
                .entries
                .into_iter()
                .map(|entry| {
                    let registered = archive_registration(&entry.work_item_id);
                    let binding = if registered == Some(false) {
                        binding::governance(&root, &entry)
                    } else {
                        binding::GovernanceBinding::Invalid
                    };
                    let row_links = row_links_valid(&entry.work_item_id, &entry.parity_rows);
                    if let Some(review) = hosted
                        && ordinary_archives.is_some_and(|ids| ids.contains(&entry.work_item_id))
                        && entry.work_item_id == review.work_item_id
                        && entry.pull_request == review.pull_request
                        && registered == Some(false)
                        && row_links
                        && local_lifecycle::registration_timestamp_is_valid(&entry)
                        && matches!(&binding,
                            binding::GovernanceBinding::Bound {
                                base_branch, ordinary_report_remote: Some(_),
                            } if base_branch == &review.base_branch)
                        && local_history::Append::at_revision(&root, &review.source).is_ok_and(
                            |append| {
                                append.proves_hosted_registration(&root, &snapshot.bytes, &entry)
                            },
                        )
                    {
                        verified_hosted = Some(entry.work_item_id.clone());
                    }
                    let local_lifecycle = registered.filter(|_| local).and_then(|registered| {
                        let checkout =
                            if matches!(binding, binding::GovernanceBinding::Bound { .. }) {
                                checkout
                                    .get_or_insert_with(|| {
                                        local_history::Checkout::observe(
                                            &root,
                                            &snapshot.bytes,
                                            &reviewed_heads,
                                        )
                                        .ok()
                                    })
                                    .as_ref()
                            } else {
                                None
                            };
                        local_lifecycle::project(
                            &root, &entry, registered, row_links, &binding, checkout,
                        )
                    });
                    if ordinary_archives.is_some_and(|ids| ids.contains(&entry.work_item_id))
                        && local_lifecycle
                            .as_ref()
                            .is_some_and(local_lifecycle::Report::proves_pending)
                        && let binding::GovernanceBinding::Bound {
                            base_branch,
                            ordinary_report_remote: Some(remote),
                        } = &binding
                        && let Some(review) = entry.head_revision.as_str()
                    {
                        ordinary.insert(
                            entry.work_item_id.clone(),
                            (review.to_owned(), base_branch.clone(), remote.clone()),
                        );
                    }
                    json!({
                        "rowLinksValid": row_links,
                        "binding": binding,
                        "entry": entry,
                        "localLifecycle": local_lifecycle,
                    })
                })
                .collect::<Vec<_>>();
            let mut result = json!({"state": "checked", "entries": entries});
            let mut verified = verified_hosted.into_iter().collect::<BTreeSet<_>>();
            if let Some((review, branch, remote)) = ordinary.values().next()
                && ordinary.values().all(|candidate| {
                    (&candidate.0, &candidate.1, &candidate.2) == (review, branch, remote)
                })
                && checkout
                    .as_ref()
                    .and_then(Option::as_ref)
                    .is_some_and(|checkout| {
                        checkout.proves_ordinary_finalizations(
                            &root,
                            review,
                            branch,
                            remote,
                            ordinary.keys().map(String::as_str),
                        )
                    })
            {
                verified.extend(ordinary.into_keys());
            }
            if !verified.is_empty() {
                result["ordinaryFinalizations"] = json!(verified);
            }
            result
        }
        Err(_) => json!({"state": "invalid"}),
    }
}

pub fn source_only_registry_findings(root: &Path) -> Vec<Value> {
    let finding = |id: &str, code: &str| json!({"workItemId": id, "code": code, "path": REGISTRY, "severity": "error"});
    match load_registry(root, true) {
        Ok(snapshot) => snapshot
            .entries
            .iter()
            .map(|entry| finding(&entry.work_item_id, "pending_parity_work_item_missing"))
            .collect(),
        Err(_) => vec![finding("repository", "invalid_pending_parity_registry")],
    }
}

fn legacy_version_one(value: &Value) -> bool {
    value == &Value::Bool(true) || (value.is_f64() && value.as_f64() == Some(1.0))
}

pub fn row_links_valid(id: &str, value: &Value) -> bool {
    let Some(short) = governance_short_work_item_id(id) else {
        return false;
    };
    pending_parity_rows(value).is_ok_and(|mut rows| {
        rows.all(|(row, document)| validate_pending_parity_row(row, id, &short, document).is_ok())
    })
}

fn valid_work_item(id: &str) -> bool {
    let Some((number, slug)) = id.strip_prefix("WI-").and_then(|id| id.split_once('-')) else {
        return false;
    };
    let digits = number.trim_end_matches(|letter: char| letter.is_ascii_alphabetic());
    !digits.is_empty()
        && number.len() - digits.len() <= 1
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && slug
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

impl PullRequest {
    fn valid_url(&self) -> bool {
        let suffix = format!("/pull/{}", self.number);
        let repository = self
            .url
            .strip_prefix("https://github.com/")
            .and_then(|url| url.strip_suffix(&suffix))
            .and_then(|url| url.split_once('/'));
        self.number > 0
            && repository.is_some_and(|(owner, name)| {
                !owner.is_empty() && !name.is_empty() && !name.contains('/')
            })
    }
}

#[cfg(test)]
mod source_only_tests {
    use super::*;

    #[test]
    fn reports_invalid_registry_without_accepting_unsupported_fields() {
        let repository = tempfile::tempdir().unwrap();
        let path = repository.path().join(REGISTRY);
        assert!(source_only_registry_findings(repository.path()).is_empty());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for text in [
            "{",
            r#"{"schemaVersion":1,"schemaVersion":1,"entries":[]}"#,
            r#"{"schemaVersion":1,"entries":[],"unknown":null}"#,
            r#"{"schemaVersion":2,"entries":[]}"#,
            r#"{"schemaVersion":1,"entries":[{"pullRequest":{"number":18446744073709551616}}]}"#,
            r#"{"schemaVersion":1,"entries":[{"ignored":NaN}]}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(
                source_only_registry_findings(repository.path()),
                vec![json!({
                    "workItemId": "repository",
                    "code": "invalid_pending_parity_registry",
                    "path": REGISTRY,
                    "severity": "error",
                })],
                "{text}"
            );
        }
        for text in [
            r#"{"schemaVersion":true,"entries":[]}"#,
            r#"{"schemaVersion":1.0,"entries":[]}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert!(
                source_only_registry_findings(repository.path()).is_empty(),
                "{text}"
            );
        }
    }
}
