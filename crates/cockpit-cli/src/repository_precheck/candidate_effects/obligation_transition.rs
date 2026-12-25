use super::{MANIFEST, git};
use anyhow::{Context, Result, ensure};
use cockpit_verification::gate_plan::{GateManifest, load_manifest};
use cockpit_verification::incremental_impact::{
    ChangedPath, ObligationDelta, ObligationId, RetirementReceipt, obligation_registration_digest,
    pending_retirement_receipts, reconcile_obligations,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) struct Transition {
    delta: ObligationDelta,
    expected: BTreeSet<ObligationId>,
    required_local: BTreeSet<ObligationId>,
    digests: BTreeMap<String, cockpit_core::Digest>,
    observed: Vec<RetirementReceipt>,
}

impl Transition {
    pub(super) fn discover(
        root: &Path,
        base: &str,
        head: &str,
        candidate: &GateManifest,
        changes: &[ChangedPath],
    ) -> Result<Self> {
        let before = committed_manifest(root, base)?;
        let after = committed_manifest(root, head)?;
        ensure!(
            &after == candidate,
            "candidate manifest differs from committed source"
        );
        let delta = reconcile_obligations(&before, &after, changes);
        let expected = cockpit_verification::retirement_policy::prepared_retirement_checks(
            root,
            base,
            candidate,
            &delta.removed,
        )
        .map_err(anyhow::Error::msg)?;
        let digests = expected
            .iter()
            .map(|obligation| {
                let ObligationId::Gate(id) = obligation else {
                    anyhow::bail!("retirement successor must be a local Gate");
                };
                let digest =
                    obligation_registration_digest(candidate, obligation)?.with_context(|| {
                        format!("missing committed retirement registration for {id}")
                    })?;
                Ok((id.clone(), digest))
            })
            .collect::<Result<_>>()?;
        let required_local = delta
            .added
            .union(&delta.surviving_affected)
            .filter(|id| match id {
                ObligationId::Gate(id) => candidate
                    .gates
                    .iter()
                    .any(|gate| &gate.id == id && gate.candidate_preflight.is_some()),
                ObligationId::PrePush(id) => candidate
                    .pre_push_regressions
                    .iter()
                    .any(|regression| &regression.id == id),
            })
            .cloned()
            .collect();
        Ok(Self {
            delta,
            expected,
            required_local,
            digests,
            observed: Vec::new(),
        })
    }

    pub(super) fn require_assigned(
        &self,
        selected: impl IntoIterator<Item = ObligationId>,
    ) -> Result<()> {
        let selected: BTreeSet<_> = selected.into_iter().collect();
        let missing: Vec<_> = self.required_local.difference(&selected).collect();
        ensure!(
            missing.is_empty(),
            "affected verification obligations missing from the local/native plan: {missing:?}"
        );
        Ok(())
    }

    pub(super) fn require_selected<'a>(
        &self,
        candidates: impl IntoIterator<Item = &'a str>,
    ) -> Result<()> {
        let selected: BTreeSet<_> = candidates.into_iter().collect();
        let missing: Vec<_> = self
            .digests
            .keys()
            .filter(|id| !selected.contains(id.as_str()))
            .collect();
        ensure!(
            missing.is_empty(),
            "retirement successor(s) missing from exact local execution: {missing:?}"
        );
        Ok(())
    }

    pub(super) fn record_success(&mut self, head: &str, id: &str) {
        if let Some(digest) = self.digests.get(id) {
            self.observed.push(RetirementReceipt {
                candidate_revision: head.to_owned(),
                obligation: ObligationId::Gate(id.to_owned()),
                registration_digest: digest.clone(),
            });
        }
    }

    pub(super) fn require_complete(&self, candidate: &GateManifest, head: &str) -> Result<()> {
        let pending = pending_retirement_receipts(candidate, head, &self.expected, &self.observed)?;
        ensure!(
            pending.is_empty(),
            "retirement successor execution evidence is missing or stale: {pending:?}"
        );
        Ok(())
    }

    pub(super) fn planned(&self) -> serde_json::Value {
        serde_json::json!({
            "added": self.delta.added.len(),
            "registrationChanged": self.delta.registration_changed.len(),
            "removed": self.delta.removed.len(),
            "survivingAffected": self.delta.surviving_affected.len(),
            "retirementChecksPending": self.expected.len(),
        })
    }
}

fn committed_manifest(root: &Path, revision: &str) -> Result<GateManifest> {
    let entry = format!("{revision}:{MANIFEST}");
    cockpit_git::with_observation_deadline(Instant::now() + Duration::from_secs(30), || {
        let metadata = git(root, &["ls-tree", "-z", revision, "--", MANIFEST])?;
        ensure!(
            metadata.starts_with(b"100644 blob ")
                && metadata.ends_with(format!("\t{MANIFEST}\0").as_bytes())
                && metadata.iter().filter(|byte| **byte == 0).count() == 1,
            "verification manifest is not a regular committed blob at {revision}"
        );
        let bytes = git(root, &["cat-file", "blob", &entry])
            .with_context(|| format!("verification manifest unavailable at {revision}"))?;
        Ok(load_manifest(&bytes)?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_and_new_local_obligations_cannot_disappear_or_share_an_id() {
        let gate = ObligationId::Gate("same-id".into());
        let regression = ObligationId::PrePush("same-id".into());
        let transition = Transition {
            delta: ObligationDelta::default(),
            expected: BTreeSet::new(),
            required_local: BTreeSet::from([gate.clone(), regression.clone()]),
            digests: BTreeMap::new(),
            observed: Vec::new(),
        };
        assert!(transition.require_assigned([gate.clone()]).is_err());
        assert!(transition.require_assigned([regression.clone()]).is_err());
        transition.require_assigned([gate, regression]).unwrap();
    }
}
