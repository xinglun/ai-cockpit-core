use super::{post_merge_sync_error, signed_layout_blob_oid, signed_layout_evidence};
use crate::lifecycle_lock_guard::archive_transaction::ARCHIVE_PUBLICATION_AUTHORITY_FIELD;
use crate::task_authorization::{
    ArchivePublicationAuthority, HistoricalArchiveAuthorityFacts,
    validate_historical_archive_authority,
};
use crate::{Digest, ObserverError};
use cockpit_git::GitRepository;
use cockpit_protocol::Contract;
use serde_json::Value;
use std::path::Path;

pub(super) struct ArchiveRevisions<'a> {
    pub(super) parent: &'a str,
    pub(super) finish: &'a str,
    pub(super) archive: &'a str,
    pub(super) combined: bool,
}

pub(super) fn verify_if_protected(
    root: &Path,
    checkout: &Path,
    id: &str,
    revisions: ArchiveRevisions<'_>,
    manifest: &Value,
) -> Result<(), ObserverError> {
    let ArchiveRevisions {
        parent,
        finish,
        archive,
        combined,
    } = revisions;
    let archive_path = root.join(format!(".ai/work-items/archive/{id}.archive.json"));
    let unsupported = || ObserverError::HistoricalArchiveAuthorityUnavailable {
        path: archive_path.clone(),
    };
    let raw_authority = manifest
        .get(ARCHIVE_PUBLICATION_AUTHORITY_FIELD)
        .ok_or_else(unsupported)?;
    let invalid = || {
        post_merge_sync_error(
            root,
            "committed historical archive authority binding is invalid",
        )
    };
    let authority = decode_canonical_authority(root, raw_authority)?;
    let git = GitRepository::discover(root).map_err(|_| invalid())?;
    let observed = |revision: &str, path: &str| {
        signed_layout_evidence(&git, revision, path).map_err(|_| invalid())
    };
    let manifest_path = format!(".ai/work-items/archive/{id}.archive.json");
    if observed(archive, &manifest_path)?.json != *manifest {
        return Err(invalid());
    }
    if combined {
        return Err(unsupported());
    }
    let active = format!(".ai/work-items/active/{id}");
    let contract_path = format!("{active}.contract.json");
    let active_contract = observed(parent, &contract_path)?;
    if observed(finish, &contract_path)?.oid != active_contract.oid
        || observed(
            archive,
            &format!(".ai/work-items/archive/{id}.contract.json"),
        )?
        .bytes
            != active_contract.bytes
    {
        return Err(invalid());
    }
    let contract: Contract =
        serde_json::from_value(active_contract.json.clone()).map_err(|_| invalid())?;
    contract.validate().map_err(|_| invalid())?;
    let repository_id = manifest["repositoryId"].as_str().ok_or_else(invalid)?;
    if crate::repository_id(checkout).as_str() != repository_id {
        return Err(invalid());
    }
    let summary = observed(parent, &format!("{active}.summary.json"))?;
    let finished = observed(finish, &format!("{active}.summary.json"))?;
    for value in [&summary.json, &finished.json] {
        if value["repositoryId"] != repository_id || value["workItemId"] != id {
            return Err(invalid());
        }
    }
    let owner = &summary.json["decisionEvidence"];
    let contract_digest =
        cockpit_protocol::digest_json(&active_contract.json).map_err(|_| invalid())?;
    if owner["contractDigest"] != serde_json::json!(contract_digest)
        || finished.json["decisionEvidence"] != *owner
        || !summary.json["activationContinuity"].is_null()
        || !summary.json["activationRecovery"].is_null()
    {
        return Err(unsupported());
    }
    let owner_digest = cockpit_protocol::digest_json(owner).map_err(|_| invalid())?;
    let hex = owner_digest
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(invalid)?;
    let canonical = format!(".ai/decisions/{id}.preflight-review.json");
    let indexed = format!(".ai/decisions/{id}.preflight-review.{hex}.json");
    let optional = |revision: &str, path: &str| {
        signed_layout_blob_oid(&git, revision, path)
            .map_err(|_| invalid())?
            .map(|_| observed(revision, path))
            .transpose()
    };
    let matched = match optional(parent, &canonical)? {
        Some(value) if value.json == *owner => (canonical, value),
        _ => (indexed.clone(), observed(parent, &indexed)?),
    };
    if matched.1.json != *owner
        || matched.1.oid != observed(finish, &matched.0)?.oid
        || matched.1.oid != observed(archive, &matched.0)?.oid
    {
        return Err(invalid());
    }
    verify_direct_history(&git, root, checkout, parent, id, &contract_digest)?;
    if crate::governance_controls::preflight_decision_evidence_state(checkout, id, &contract_digest)
        != crate::governance_controls::PreflightDecisionEvidenceState::Valid
    {
        return Err(invalid());
    }
    let grant = authority
        .grant_id
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(invalid)?;
    let end_path = format!(".ai/decisions/{id}.task-authorization.{grant}.terminated.json");
    let termination = optional(parent, &end_path)?;
    if termination.as_ref().map(|record| &record.oid)
        != optional(archive, &end_path)?
            .as_ref()
            .map(|record| &record.oid)
    {
        return Err(invalid());
    }
    let occurred_at = manifest["occurredAt"]
        .as_str()
        .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
        .ok_or_else(invalid)?;
    validate_historical_archive_authority(
        root,
        HistoricalArchiveAuthorityFacts {
            repository_id,
            work_item_id: id,
            contract: &contract,
            contract_value: &active_contract.json,
            owner,
            occurred_at: occurred_at.to_utc(),
            termination: termination.map(|record| record.json),
        },
        &authority,
    )
}

fn decode_canonical_authority(
    root: &Path,
    raw: &Value,
) -> Result<ArchivePublicationAuthority, ObserverError> {
    let invalid_token =
        || post_merge_sync_error(root, "malformed historical archive authority token");
    let parsed: ArchivePublicationAuthority =
        serde_json::from_value(raw.clone()).map_err(|_| invalid_token())?;
    for digest in [
        &parsed.grant_id,
        &parsed.owner_receipt_digest,
        &parsed.scope_digest,
    ] {
        if !digest
            .as_str()
            .parse::<Digest>()
            .is_ok_and(|canonical| canonical == *digest)
        {
            return Err(invalid_token());
        }
    }
    Ok(parsed)
}

fn verify_direct_history(
    git: &GitRepository,
    root: &Path,
    checkout: &Path,
    parent: &str,
    id: &str,
    digest: &Digest,
) -> Result<(), ObserverError> {
    let invalid = || post_merge_sync_error(root, "historical archive owner evidence is invalid");
    let unsupported = || ObserverError::HistoricalArchiveAuthorityUnavailable {
        path: root.join(format!(".ai/work-items/archive/{id}.archive.json")),
    };
    let evidence = format!(".ai/evidence/{id}.contract-amendments/");
    let corrections = format!(".ai/decisions/{id}.review-correction.");
    let activation = format!(".ai/evidence/{id}.activation-");
    let reviews = format!(".ai/decisions/{id}.preflight-review");
    let tree = cockpit_git::with_read_only_observation(|| {
        git.committed_tree_bounded(parent, cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES)
    })
    .map_err(|_| invalid())?;
    if !tree.success || (!tree.stdout.is_empty() && tree.stdout.last() != Some(&0)) {
        return Err(invalid());
    }
    let list = std::str::from_utf8(&tree.stdout).map_err(|_| invalid())?;
    for entry in list.split_terminator('\0') {
        let (_, path) = entry.split_once('\t').ok_or_else(invalid)?;
        if path.starts_with(&activation) {
            return Err(unsupported());
        }
        if !path.starts_with(&evidence)
            && !path.starts_with(&corrections)
            && !path.starts_with(&reviews)
        {
            continue;
        }
        let blob = signed_layout_evidence(git, parent, path).map_err(|_| invalid())?;
        if std::fs::read(checkout.join(path)).map_err(|_| invalid())? != blob.bytes {
            return Err(invalid());
        }
        let prepared = &blob.json["prepared"];
        if !prepared["delegatedReview"].is_null()
            || !prepared["resourceTransitionOwnerReview"].is_null()
            || !prepared["resourceTransitionCheckpointBaseline"].is_null()
            || !prepared["request"]["developmentReview"].is_null()
        {
            return Err(unsupported());
        }
    }
    let history = crate::read_work_item_contract_amendments(checkout, id)?;
    crate::contract_amendment::validate_transition_chain(checkout, id, &history, Some(digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_historical_archive_digest_is_rejected_before_git_lookup() {
        let root = Path::new("not-a-git-repository");
        let token = serde_json::json!({
            "grantId":Digest::sha256_bytes(b"grant"),
            "ownerReceiptDigest":Digest::sha256_bytes(b"owner"),
            "scopeDigest":Digest::sha256_bytes(b"scope"),
        });
        assert!(decode_canonical_authority(root, &token).is_ok());
        for (field, raw) in [
            ("grantId", "sha256:../../other/foreign".into()),
            (
                "ownerReceiptDigest",
                token["ownerReceiptDigest"].as_str().unwrap().to_uppercase(),
            ),
            ("scopeDigest", "sha256:not-a-scope".into()),
            ("unexpectedKey", "unrecognized-value".into()),
        ] {
            let mut changed = token.clone();
            changed[field] = raw.into();
            let manifest = serde_json::json!({
                (ARCHIVE_PUBLICATION_AUTHORITY_FIELD): changed,
            });
            let error = verify_if_protected(
                root,
                root,
                "WI-040-x",
                ArchiveRevisions {
                    parent: "missing-parent",
                    finish: "missing-finish",
                    archive: "missing-archive",
                    combined: false,
                },
                &manifest,
            )
            .unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("malformed historical archive authority token")
            );
        }
    }
}
