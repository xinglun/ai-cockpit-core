use super::*;

#[path = "observation_rule.rs"]
mod observation_rule;

pub(crate) struct CommittedArchiveCleanup {
    pub(crate) phase: String,
    pub(crate) manifest_digest: Digest,
    pub(crate) active_duplicates: u64,
}

impl CommittedArchiveCleanup {
    pub(crate) fn preserves_close(
        &self,
        confirmed_close: bool,
        invalid_frozen_usage: bool,
    ) -> bool {
        observation_rule::preserve_withdrawn_archive_close!(
            self.phase == "archived",
            confirmed_close,
            invalid_frozen_usage
        )
    }
}

pub(crate) fn observe_withdrawn_committed_cleanup(
    root: &Path,
    wi: &str,
) -> Result<Option<CommittedArchiveCleanup>, ObserverError> {
    let (subject, _) = inherited_subject(root, wi);
    let Some(subject) = subject else {
        let plan = root.join(format!(
            ".ai/locks/{PRIVATE_RECORDS}/.{wi}.archive-publication.json"
        ));
        return match fs::symlink_metadata(&plan) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Ok(_) | Err(_) => Err(fault(
                &plan,
                "archive_cleanup_unconfirmed: observation requires the original custody lock; preserve the originals",
            )),
        };
    };
    subject.require_subject(root, wi)?;
    let (plan_name, manifest_name, _) = names(&subject);
    let Some(records) = records(&subject, false)? else {
        return Ok(None);
    };
    let Some(plan_bytes) = records.read(&plan_name)? else {
        return Ok(None);
    };
    let plan_path = records.path.join(&plan_name);
    let plan: Plan = serde_json::from_value(parse_governance_json(&plan_path, &plan_bytes)?)
        .map_err(|error| fault(&plan_path, &error.to_string()))?;
    if plan.receipt.is_some() {
        return Ok(None);
    }
    let areas = Areas::open(&subject)?;
    validate_plan_inventory(&subject, &areas, &plan_path, &plan, false)?;
    let Some(manifest_bytes) = areas.archive.read(&manifest_name)? else {
        return Ok(None);
    };
    let mismatch = || {
        fault(
            &plan_path,
            "archive_cleanup_unconfirmed: pending archive is not an exact verified commit; preserve the originals",
        )
    };
    if Digest::sha256_bytes(&manifest_bytes) != plan.manifest {
        return Err(mismatch());
    }
    let mut active_duplicates = 0u64;
    for item in &plan.inventory {
        match areas.active.present(&item.name, item.active.as_ref())? {
            Presence::Exact => active_duplicates += 1,
            Presence::Missing => (),
            Presence::Different => return Err(mismatch()),
        }
        if areas.archive.present(&item.name, Some(&item.archived))? != Presence::Exact {
            return Err(mismatch());
        }
    }
    let manifest = validate_manifest_binding(
        &subject,
        &areas.archive.path.join(&manifest_name),
        &manifest_bytes,
        &plan,
    )?;
    let verified = crate::verify_archive_manifest_with_report_options(root, wi, &manifest, None)?;
    subject.require_subject(root, wi)?;
    if !observation_rule::observe_exact_cleanup_hold!(
        verified.archive_manifest_digest == plan.manifest,
        verified.markdown_digest_mismatch.is_none()
    ) {
        return Err(mismatch());
    }
    Ok(Some(CommittedArchiveCleanup {
        phase: manifest["state"]
            .as_str()
            .expect("checked terminal state")
            .into(),
        manifest_digest: plan.manifest,
        active_duplicates,
    }))
}
