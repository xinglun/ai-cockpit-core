use super::binding_rule::ordinary_cleanup_custody_matches;
use super::{Digest, ObserverError, OrdinaryCleanupBinding, Path, Serialize};
use crate::{evidence_store, legacy_closeout_source, lifecycle_lock_guard};

pub(super) fn ready_for_cleanup(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
    observed: &[&str],
    preserve: Option<&Digest>,
) -> Result<bool, ObserverError> {
    let id = &binding.work_item_id;
    let expected = [
        format!(".ai/evidence/.cockpit-transactions/.{id}.verification-selected"),
        format!(".ai/evidence/.cockpit-transactions/.{id}.verification-result"),
        format!(".ai/work-items/active/.cockpit-transactions/.{id}.verification-result"),
    ];
    if observed.len() != expected.len()
        || !expected
            .iter()
            .all(|path| observed.contains(&path.as_str()))
    {
        return Ok(false);
    }
    let fault = |relative: &str| ObserverError::State {
        path: root.join(relative),
        message: "ordinary_cleanup_verification_custody_unconfirmed".into(),
    };
    let contract_path = format!(".ai/work-items/archive/{id}.contract.json");
    let evidence_path = format!(".ai/evidence/{id}.verification.json");
    let git = cockpit_git::GitRepository::discover(root).map_err(|_| fault(&contract_path))?;
    let committed_head = || {
        git.committed_head_bounded()
            .map_err(|_| fault(&contract_path))
    };
    let revision = committed_head()?;
    let read_landed = |relative: &str| {
        let bytes = legacy_closeout_source::optional_read(root, relative)?
            .ok_or_else(|| fault(relative))?;
        if crate::committed_archive_record(&git, &revision, relative).as_deref()
            != Some(bytes.as_slice())
        {
            return Err(fault(relative));
        }
        if committed_head()? != revision {
            return Err(fault(relative));
        }
        Ok(bytes)
    };
    let contract = read_landed(&contract_path)?;
    let evidence = read_landed(&evidence_path)?;
    let worktree = Path::new(&binding.worktree_path);
    let capture = || {
        lifecycle_lock_guard::observe_retained_cleanup_record(worktree, id, &contract, &evidence)
    };
    let records = capture()?.ok_or_else(|| fault(&evidence_path))?;
    let Some(digest) = preserve else {
        return Ok(true);
    };
    let name = format!(
        "cleanup-verification-{}.json",
        digest.to_string().trim_start_matches("sha256:")
    );
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Custody<'a> {
        schema_version: u32,
        binding: &'a OrdinaryCleanupBinding,
        binding_digest: &'a Digest,
        records: [(&'a str, &'a [u8]); 3],
    }
    let value = Custody {
        schema_version: 1,
        binding,
        binding_digest: digest,
        records: std::array::from_fn(|index| (expected[index].as_str(), records[index].as_slice())),
    };
    let bytes = serde_json::to_vec(&value).map_err(|_| fault(&contract_path))?;
    let pinned = legacy_closeout_source::PinnedRoot::open(root)?;
    let dir = pinned.directory()?;
    let ai = evidence_store::open_cap_directory_nofollow_strict(&dir, ".ai", &root.join(".ai"))?;
    let locks_path = root.join(".ai/locks");
    let locks = evidence_store::open_cap_directory_nofollow_strict(&ai, "locks", &locks_path)?;
    let path = locks_path.join(&name);
    evidence_store::write_cap_immutable_checked(&locks, &name, &path, &bytes, || {
        pinned.require_current()?;
        if capture()?.as_ref() != Some(&records)
            || read_landed(&contract_path)? != contract
            || read_landed(&evidence_path)? != evidence
        {
            return Err(fault(&evidence_path));
        }
        Ok(())
    })?;
    let read_back =
        legacy_closeout_source::read_regular_cap_bounded(&locks, &name, &path, bytes.len() as u64)?;
    pinned.require_current()?;
    Ok(ordinary_cleanup_custody_matches!(
        read_back,
        bytes,
        capture()?.as_ref(),
        &records,
        committed_head()?,
        revision
    ))
}
