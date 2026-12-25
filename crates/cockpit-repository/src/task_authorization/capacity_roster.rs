use super::batch_manifest_review_rule::{
    capacity_roster_subject, exact_capacity_roster_observation,
};
use super::{ObserverError, error};
use crate::governance::effective_project_rule::{
    ConfiguredRuleReviewBase, observe_configured_ordinary_rule_transport,
};
use cap_fs_ext::DirExt;
use cap_std::{ambient_authority, fs::Dir};
use cockpit_core::Digest;
use cockpit_git::{GitRepository, GitTopologyKind};
use cockpit_protocol::{TaskAuthorizationBatchDecision, TaskAuthorizationBatchReceipt};
use serde::{Deserialize, Serialize};
use std::{io::ErrorKind, path::Path};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct EffectiveCapacityRoster {
    repository: Digest,
    endpoint: Digest,
    reference: Digest,
    origin: Digest,
    initial_tip: String,
    rule_bytes: Digest,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BoundRoster {
    capacity: EffectiveCapacityRoster,
    manifest: Digest,
    receipt: Digest,
}

pub(crate) fn observe_active_capacity(
    root: &Path,
) -> Result<Option<EffectiveCapacityRoster>, ObserverError> {
    use ConfiguredRuleReviewBase::Current;
    let (base, target) = observe_configured_ordinary_rule_transport(root)
        .map_err(|_| error(root, "capacity_roster_configured_source_unavailable"))?;
    let Current {
        oid,
        publication_budget: Some(budget),
        rules_digest,
        ..
    } = base
    else {
        return Ok(None);
    };
    if !budget.is_capacity_only() {
        return Err(error(
            root,
            "capacity_roster_legacy_section_is_not_active_capacity",
        ));
    }
    Ok(Some(EffectiveCapacityRoster {
        repository: target
            .repository_id
            .parse()
            .map_err(|_| error(root, "invalid capacity repository"))?,
        endpoint: target.endpoint,
        reference: Digest::sha256_bytes(target.full_ref.as_bytes()),
        origin: budget.origin().clone(),
        initial_tip: oid,
        rule_bytes: rules_digest,
    }))
}

/// The budget origin this clone already enrolled for `repository`, if any.
/// The configured target only describes its current tip, so a rule file deleted
/// outside review would otherwise read as "never enrolled". An unreadable record
/// is `Err`, never "not enrolled".
pub(crate) fn retained_enrollment_origin(
    journal: &Dir,
    journal_path: &Path,
    repository: &Digest,
) -> Result<Option<Digest>, ()> {
    for (index, entry) in journal.entries().map_err(drop)?.enumerate() {
        let name = entry.map_err(drop)?.file_name();
        let name = name.to_str().ok_or(())?;
        if index >= 4096 {
            return Err(());
        }
        if !(name.starts_with("roster-") && name.ends_with(".json")) {
            continue;
        }
        let bytes = crate::legacy_closeout_source::read_regular_cap_bounded(
            journal,
            name,
            &journal_path.join(name),
            4096,
        )
        .map_err(drop)?;
        crate::reject_duplicate_json_keys(&bytes).map_err(drop)?;
        let roster: BoundRoster = serde_json::from_slice(&bytes).map_err(drop)?;
        if &roster.capacity.repository == repository {
            return Ok(Some(roster.capacity.origin));
        }
    }
    Ok(None)
}

impl EffectiveCapacityRoster {
    pub(crate) fn scope_digest(&self) -> Option<Digest> {
        let (repository, origin) = capacity_roster_subject!(&self.repository, &self.origin);
        cockpit_protocol::digest_json(&("configured-publication-roster-v1", repository, origin))
            .ok()
    }

    pub(crate) fn same_active_target(
        &self,
        repository: &Digest,
        endpoint: &Digest,
        reference: &Digest,
    ) -> bool {
        &self.repository == repository && &self.endpoint == endpoint && &self.reference == reference
    }

    pub(crate) fn read_bound_receipt(
        &self,
        primary: &Path,
    ) -> Option<TaskAuthorizationBatchReceipt> {
        let git = GitRepository::discover(primary).ok()?;
        let layout = git.topology().ok()?;
        if layout.kind != GitTopologyKind::PrimaryWorktree || layout.worktree_path != primary {
            return None;
        }
        let common = Dir::open_ambient_dir(&layout.common_dir, ambient_authority()).ok()?;
        let journal = "cockpit-rule-submissions-v2";
        let directory = common.open_dir_nofollow(journal).ok()?;
        let scope = self.scope_digest()?;
        let name = format!("roster-{}.json", scope.as_str().strip_prefix("sha256:")?);
        let path = layout.common_dir.join(journal).join(&name);
        let bytes =
            crate::legacy_closeout_source::read_regular_cap_bounded(&directory, &name, &path, 4096)
                .ok()?;
        crate::reject_duplicate_json_keys(&bytes).ok()?;
        let roster: BoundRoster = serde_json::from_slice(&bytes).ok()?;
        if !exact_capacity_roster_observation!(self, &roster.capacity) {
            return None;
        }
        let receipt =
            super::read_task_authorization_batch_receipt(primary, &roster.manifest).ok()?;
        if receipt.receipt_digest != roster.receipt
            || receipt.review.decision != TaskAuthorizationBatchDecision::ConfirmReview
            || git.topology().ok()? != layout
        {
            return None;
        }
        Some(receipt)
    }

    pub(super) fn tip(&self) -> &str {
        &self.initial_tip
    }

    pub(super) fn matches_target(
        &self,
        target: Option<&cockpit_protocol::TaskAuthorizationTarget>,
    ) -> bool {
        target.is_some_and(|target| {
            target.provider == "git"
                && self.endpoint.as_str() == target.repository
                && Digest::sha256_bytes(target.base_branch.as_bytes()) == self.reference
        })
    }

    pub(super) fn retain_receipt(
        &self,
        primary: &Path,
        receipt: &TaskAuthorizationBatchReceipt,
    ) -> Result<(), ObserverError> {
        if receipt.review.decision != TaskAuthorizationBatchDecision::ConfirmReview {
            return Ok(());
        }
        let unavailable = || {
            error(
                primary,
                "capacity_roster_binding_unavailable_or_already_bound",
            )
        };
        if self.repository.as_str() != receipt.repository_id
            || observe_active_capacity(primary)?.as_ref() != Some(self)
        {
            return Err(unavailable());
        }
        let git = GitRepository::discover(primary).map_err(|_| unavailable())?;
        let layout = git.topology().map_err(|_| unavailable())?;
        if layout.kind != GitTopologyKind::PrimaryWorktree || layout.worktree_path != primary {
            return Err(unavailable());
        }
        let common = Dir::open_ambient_dir(&layout.common_dir, ambient_authority())
            .map_err(|_| unavailable())?;
        const JOURNAL: &str = "cockpit-rule-submissions-v2";
        match common.create_dir(JOURNAL) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return Err(unavailable()),
        }
        let directory = common
            .open_dir_nofollow(JOURNAL)
            .map_err(|_| unavailable())?;
        let scope = self.scope_digest().ok_or_else(unavailable)?;
        let filename = format!(
            "roster-{}.json",
            scope
                .as_str()
                .strip_prefix("sha256:")
                .ok_or_else(unavailable)?
        );
        let path = layout.common_dir.join(JOURNAL).join(&filename);
        let bytes = serde_json::to_vec(&BoundRoster {
            capacity: self.clone(),
            manifest: receipt.manifest.manifest_digest.clone(),
            receipt: receipt.receipt_digest.clone(),
        })
        .map_err(|_| unavailable())?;
        crate::evidence_store::write_cap_immutable_checked(
            &directory,
            &filename,
            &path,
            &bytes,
            || {
                if git.topology().ok().as_ref() != Some(&layout)
                    || observe_active_capacity(primary)?.as_ref() != Some(self)
                {
                    return Err(unavailable());
                }
                Ok(())
            },
        )?;
        if !crate::legacy_closeout_source::read_regular_cap_bounded(
            &directory, &filename, &path, 4096,
        )
        .is_ok_and(|observed| observed == bytes)
        {
            return Err(unavailable());
        }
        Ok(())
    }
}

#[cfg(test)]
mod retained_enrollment_tests {
    use super::*;

    #[test]
    fn an_unreadable_roster_record_is_never_read_as_not_enrolled() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        let journal = Dir::open_ambient_dir(path, ambient_authority()).unwrap();
        let repository = Digest::sha256_bytes(b"repository");
        let observe = || retained_enrollment_origin(&journal, path, &repository);
        assert_eq!(observe(), Ok(None));
        std::fs::write(path.join("roster-damaged.json"), b"{}").unwrap();
        assert_eq!(observe(), Err(()));
    }
}
