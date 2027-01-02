use super::{
    Contract, Digest, PROFILE_POLICY_PATH, ProjectProfilePolicy, RepositorySnapshot,
    linked_profile_at_base, read_linked_profile_policy, reject_duplicate_json_keys,
    validate_profile_policy,
};
use cockpit_git::{GitRepository, with_read_only_observation};
use cockpit_protocol::probe_outcome::{
    ProbeOutcomeBinding, ProbeOutcomeEvidence, ProbeOutcomeFacts, ProbeOutcomeSummary,
    project_probe_outcome,
};
use std::{collections::BTreeSet, path::Path};

pub(crate) fn completed_linked_update(
    root: &Path,
    contract: &Contract,
    snapshot: &RepositorySnapshot,
    contract_digest: &Digest,
    source_snapshot_digest: &Digest,
) -> Option<Box<ProbeOutcomeSummary>> {
    with_read_only_observation(|| {
        let policy_path = root.join(PROFILE_POLICY_PATH);
        let pinned = crate::legacy_closeout_source::PinnedRoot::open(root).ok()?;
        let directory = pinned.directory().ok()?;
        let candidate = read_linked_profile_policy(root, &directory).ok()??;
        let git = GitRepository::discover(root).ok()?;
        let head = snapshot.head.as_deref()?;
        let base = &contract.base_revision;
        if linked_profile_at_base(&git, head, &policy_path).ok()?? != candidate {
            return None;
        }
        let previous = linked_profile_at_base(&git, base, &policy_path).ok()??;
        let candidate_policy = bound_policy(&candidate, contract)?;
        let previous_policy = bound_policy(&previous, contract)?;
        let (old, new) = exact_replacement(
            &previous_policy.approved_boundaries.critical_paths,
            &candidate_policy.approved_boundaries.critical_paths,
        )?;
        if [old, new, PROFILE_POLICY_PATH].iter().any(|path| {
            !super::super::declared_scope_allows_path(&contract.scope, &contract.out_of_scope, path)
        }) {
            return None;
        }
        let paths = git.observe_scope_paths(base, head).ok()?;
        if [old, new].iter().any(|path| {
            !paths
                .committed_paths
                .iter()
                .any(|candidate| candidate == path)
                || paths
                    .working_paths
                    .iter()
                    .any(|candidate| candidate == path)
        }) {
            return None;
        }
        let original = regular_blob(&git, base, old)??;
        if regular_blob(&git, base, new)?.is_some()
            || regular_blob(&git, head, old)?.is_some()
            || regular_blob(&git, head, new)?? != original
            || read_linked_profile_policy(root, &directory).ok()?? != candidate
        {
            return None;
        }
        pinned.require_current().ok()?;
        let current = ProbeOutcomeBinding {
            repository_id: contract.repository_id.clone(),
            work_item_id: contract.work_item_id.clone(),
            contract_digest: contract_digest.clone(),
            source_snapshot_digest: source_snapshot_digest.clone(),
            declaration_policy_digest: Digest::sha256_bytes(&candidate),
        };
        let probe_id = format!("critical_path_replacement:{old} -> {new}");
        let policy_evidence = |bytes: &[u8]| ProbeOutcomeEvidence {
            probe_id: probe_id.clone(),
            evidence_ref: PROFILE_POLICY_PATH.into(),
            evidence_digest: Digest::sha256_bytes(bytes),
        };
        project_probe_outcome(
            &current,
            &ProbeOutcomeFacts {
                binding: current.clone(),
                observed: vec![policy_evidence(&previous)],
                updated: vec![policy_evidence(&candidate)],
                remaining: vec![],
            },
        )
        .map(Box::new)
    })
}

fn bound_policy(bytes: &[u8], contract: &Contract) -> Option<ProjectProfilePolicy> {
    reject_duplicate_json_keys(bytes).ok()?;
    let policy: ProjectProfilePolicy = serde_json::from_slice(bytes).ok()?;
    (policy.repository_id == contract.repository_id && validate_profile_policy(&policy).is_none())
        .then_some(policy)
}

fn exact_replacement<'a>(before: &'a [String], after: &'a [String]) -> Option<(&'a str, &'a str)> {
    let old_paths = before.iter().map(String::as_str).collect::<BTreeSet<_>>();
    let new_paths = after.iter().map(String::as_str).collect::<BTreeSet<_>>();
    let only_one = |entries: Vec<&'a str>| match entries.as_slice() {
        [path] if !path.contains(['*', '?', '[']) && !path.starts_with(".ai/") => Some(*path),
        _ => None,
    };
    Some((
        only_one(old_paths.difference(&new_paths).copied().collect())?,
        only_one(new_paths.difference(&old_paths).copied().collect())?,
    ))
}

fn regular_blob(
    git: &GitRepository,
    revision: &str,
    path: &str,
) -> Option<Option<(String, String)>> {
    let output = git.committed_path_bounded(revision, path, 4096).ok()?;
    if !output.success {
        return None;
    }
    if output.stdout.is_empty() {
        return Some(None);
    }
    let entry = std::str::from_utf8(output.stdout.strip_suffix(&[0])?).ok()?;
    let (header, entered_path) = entry.split_once('\t')?;
    if entered_path != path {
        return None;
    }
    let mut parts = header.split_ascii_whitespace();
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(mode @ ("100644" | "100755")), Some("blob"), Some(id), None)
            if matches!(id.len(), 40 | 64) && id.bytes().all(|value| value.is_ascii_hexdigit()) =>
        {
            Some(Some((mode.into(), id.into())))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_positive_witness_for_ambiguous_removed_or_pattern_references() {
        let paths = |values: &[&str]| {
            values
                .iter()
                .map(|value| (*value).into())
                .collect::<Vec<String>>()
        };
        assert_eq!(
            exact_replacement(&paths(&["src/old"]), &paths(&["src/new"])),
            Some(("src/old", "src/new"))
        );
        for (before, after) in [
            (vec!["old"], vec![]),
            (vec!["old"], vec!["new", "another"]),
            (vec!["old", "another"], vec!["new"]),
            (vec!["src/*"], vec!["new"]),
            (vec!["old"], vec![".ai/new"]),
        ] {
            assert!(exact_replacement(&paths(&before), &paths(&after)).is_none());
        }
    }
}
