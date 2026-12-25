use super::{Entry, binding::GovernanceBinding, local_history::Checkout};
use crate::ArchivedDecisionProjection;
use serde::Serialize;
use std::{collections::BTreeMap, env, fs, io::ErrorKind, path::Path};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Pending,
    Stale,
    Invalid,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    otherwise: Outcome,
    by_lifecycle_state: BTreeMap<&'static str, Outcome>,
}

impl Report {
    pub(super) fn proves_pending(&self) -> bool {
        matches!(
            self.by_lifecycle_state.get("awaiting_merge_close"),
            Some(Outcome::Pending)
        )
    }

    fn otherwise(outcome: Outcome) -> Self {
        Self {
            otherwise: outcome,
            by_lifecycle_state: BTreeMap::new(),
        }
    }

    fn awaiting_merge_close(outcome: Outcome) -> Self {
        Self {
            otherwise: Outcome::Invalid,
            by_lifecycle_state: BTreeMap::from([
                ("awaiting_merge_close", outcome),
                ("closed", Outcome::Stale),
                ("recovered", Outcome::Stale),
                ("stale_awaiting_merge_close", Outcome::Stale),
            ]),
        }
    }
}

pub(super) fn is_local() -> bool {
    [
        "GITHUB_EVENT_NAME",
        "GITHUB_REF",
        "GITHUB_REF_NAME",
        "GITHUB_SHA",
        "GITHUB_EVENT_PATH",
        "GITHUB_BASE_REF",
    ]
    .into_iter()
    .all(|name| env::var_os(name).is_none_or(|value| value.is_empty()))
}

pub(super) fn project(
    root: &Path,
    entry: &Entry,
    already_registered: bool,
    row_links_valid: bool,
    binding: &GovernanceBinding,
    checkout: Option<&Checkout>,
) -> Option<Report> {
    if already_registered {
        return Some(Report::otherwise(Outcome::Stale));
    }
    let GovernanceBinding::Bound { base_branch, .. } = binding else {
        return None;
    };
    if checkout.is_some_and(|checkout| checkout.is_default(base_branch)) {
        return Some(Report::otherwise(Outcome::Stale));
    }
    let Some(repository_id) = entry.repository_id.as_str() else {
        return Some(Report::awaiting_merge_close(Outcome::Invalid));
    };
    let id = &entry.work_item_id;
    match plain_archived_decision(root, id, repository_id) {
        PlainDecision::Open => {}
        PlainDecision::Closed | PlainDecision::Invalid => {
            return Some(Report::awaiting_merge_close(Outcome::Invalid));
        }
        PlainDecision::Compatibility => return None,
    }
    if !entry
        .created_at
        .as_str()
        .is_some_and(|value| value.ends_with('Z'))
    {
        return Some(Report::awaiting_merge_close(Outcome::Invalid));
    }
    if !registration_timestamp_is_valid(entry) {
        return None;
    }
    let outcome = if !base_branch.is_empty()
        && row_links_valid
        && checkout.is_some_and(|checkout| checkout.proves_registration(entry))
    {
        Outcome::Pending
    } else {
        Outcome::Invalid
    };
    Some(Report::awaiting_merge_close(outcome))
}

pub(super) fn registration_timestamp_is_valid(entry: &Entry) -> bool {
    entry.created_at.as_str().is_some_and(|value| {
        value.ends_with('Z') && chrono::DateTime::parse_from_rfc3339(value).is_ok()
    })
}

pub(super) fn proves_plain_archived_close(root: &Path, id: &str, repository_id: &str) -> bool {
    matches!(
        plain_archived_decision(root, id, repository_id),
        PlainDecision::Closed
    )
}

pub(super) fn proves_plain_archived_open(root: &Path, id: &str, repository_id: &str) -> bool {
    matches!(
        plain_archived_decision(root, id, repository_id),
        PlainDecision::Open
    )
}

enum PlainDecision {
    Open,
    Closed,
    Invalid,
    Compatibility,
}

fn plain_archived_decision(root: &Path, id: &str, repository_id: &str) -> PlainDecision {
    let Ok((recovery, _)) = crate::recovery_decision_candidate_paths(root, id, true) else {
        return PlainDecision::Invalid;
    };
    let retry_only = crate::historical_compatibility::archive_has_only_retry_history(
        root,
        id,
        repository_id,
        &recovery,
    );
    if !recovery.is_empty() && !retry_only {
        return PlainDecision::Compatibility;
    }
    let close = root.join(format!(".ai/decisions/{id}.close.json"));
    let close_present = match fs::symlink_metadata(close) {
        Ok(_) => {
            if crate::legacy_closeout_source::has_obligation(root, id)
                || [
                    "cross-checkout-closeout-origin",
                    "cross-checkout-closeout-recovery",
                ]
                .into_iter()
                .any(|name| {
                    !matches!(
                        fs::symlink_metadata(root.join(format!(".ai/decisions/{id}.{name}.json"))),
                        Err(error) if error.kind() == ErrorKind::NotFound
                    )
                })
            {
                return PlainDecision::Compatibility;
            }
            true
        }
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(_) => return PlainDecision::Invalid,
    };
    match crate::archived_decision_projection(root, id, repository_id) {
        Ok(ArchivedDecisionProjection::Open) => PlainDecision::Open,
        Ok(ArchivedDecisionProjection::Closed) => PlainDecision::Closed,
        Ok(ArchivedDecisionProjection::UnresolvedRecovery) if retry_only && !close_present => {
            PlainDecision::Open
        }
        Ok(
            ArchivedDecisionProjection::Recovered | ArchivedDecisionProjection::UnresolvedRecovery,
        ) => PlainDecision::Compatibility,
        Ok(ArchivedDecisionProjection::InvalidClose) => PlainDecision::Compatibility,
        Err(_) => PlainDecision::Invalid,
    }
}
