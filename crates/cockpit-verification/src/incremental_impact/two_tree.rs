use std::collections::{BTreeMap, BTreeSet};

use super::{ChangeKind, ChangedPath};
use crate::gate_plan::GateManifest;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ObligationId {
    Gate(String),
    PrePush(String),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ObligationDelta {
    pub added: BTreeSet<ObligationId>,
    pub removed: BTreeSet<ObligationId>,
    pub registration_changed: BTreeSet<ObligationId>,
    pub surviving_affected: BTreeSet<ObligationId>,
}

impl ObligationDelta {
    pub fn retirement_checks(
        &self,
        replacements: &BTreeMap<ObligationId, ObligationId>,
    ) -> Result<BTreeSet<ObligationId>, Vec<ObligationId>> {
        let mut checks = BTreeSet::new();
        let mut unresolved = Vec::new();
        for retired in &self.removed {
            match replacements.get(retired) {
                Some(check)
                    if self.added.contains(check) || self.surviving_affected.contains(check) =>
                {
                    checks.insert(check.clone());
                }
                _ => unresolved.push(retired.clone()),
            }
        }
        if unresolved.is_empty() {
            Ok(checks)
        } else {
            Err(unresolved)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RetirementReceipt {
    pub candidate_revision: String,
    pub obligation: ObligationId,
    pub registration_digest: cockpit_core::Digest,
}

pub fn obligation_registration_digest(
    manifest: &GateManifest,
    obligation: &ObligationId,
) -> Result<Option<cockpit_core::Digest>, serde_json::Error> {
    let bytes = match obligation {
        ObligationId::Gate(id) => manifest
            .gates
            .iter()
            .find(|row| &row.id == id)
            .map(serde_json::to_vec)
            .transpose()?,
        ObligationId::PrePush(id) => manifest
            .pre_push_regressions
            .iter()
            .find(|row| &row.id == id)
            .map(serde_json::to_vec)
            .transpose()?,
    };
    Ok(bytes.map(|bytes| cockpit_core::Digest::sha256_bytes(&bytes)))
}

pub fn pending_retirement_receipts(
    head: &GateManifest,
    candidate_revision: &str,
    expected: &BTreeSet<ObligationId>,
    observed: &[RetirementReceipt],
) -> Result<BTreeSet<ObligationId>, serde_json::Error> {
    let mut pending = BTreeSet::new();
    for id in expected {
        let digest = obligation_registration_digest(head, id)?;
        let exact = observed
            .iter()
            .filter(|receipt| {
                receipt.candidate_revision == candidate_revision
                    && &receipt.obligation == id
                    && digest.as_ref() == Some(&receipt.registration_digest)
            })
            .count();
        if !crate::retirement_policy::admission::retirement_receipt_is_complete!(exact) {
            pending.insert(id.clone());
        }
    }
    Ok(pending)
}

pub fn reconcile_obligations(
    base: &GateManifest,
    head: &GateManifest,
    changes: &[ChangedPath],
) -> ObligationDelta {
    fn reconcile<'a, T: PartialEq + 'a>(
        old: impl Iterator<Item = (&'a str, &'a T)>,
        new: impl Iterator<Item = (&'a str, &'a T)>,
        wrap: impl Fn(String) -> ObligationId,
        applies: impl Fn(&T, &str) -> bool,
        changes: &[ChangedPath],
        out: &mut ObligationDelta,
    ) {
        let old = old.collect::<BTreeMap<_, _>>();
        let new = new.collect::<BTreeMap<_, _>>();
        for (id, before) in &old {
            let Some(after) = new.get(id) else {
                out.removed.insert(wrap((*id).into()));
                continue;
            };
            if before != after {
                out.registration_changed.insert(wrap((*id).into()));
            }
            if before != after
                || changes.iter().any(|c| match c.kind {
                    ChangeKind::Added => applies(after, &c.path),
                    ChangeKind::Deleted => applies(before, &c.path),
                    ChangeKind::Modified => applies(before, &c.path) || applies(after, &c.path),
                    _ => true,
                })
            {
                out.surviving_affected.insert(wrap((*id).into()));
            }
        }
        for id in new.keys().filter(|id| !old.contains_key(**id)) {
            out.added.insert(wrap((*id).into()));
        }
    }

    let mut out = ObligationDelta::default();
    reconcile(
        base.gates.iter().map(|row| (row.id.as_str(), row)),
        head.gates.iter().map(|row| (row.id.as_str(), row)),
        ObligationId::Gate,
        |row, path| row.impact_always || row.matches_impact_input(path),
        changes,
        &mut out,
    );
    reconcile(
        base.pre_push_regressions
            .iter()
            .map(|row| (row.id.as_str(), row)),
        head.pre_push_regressions
            .iter()
            .map(|row| (row.id.as_str(), row)),
        ObligationId::PrePush,
        |row, path| row.matches_impact_input(path),
        changes,
        &mut out,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};

    #[test]
    fn old_only_new_only_and_surviving_obligations_remain_distinct() {
        let mut base = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        base.gates.truncate(3);
        base.pre_push_regressions.clear();
        base.gates[0].impact_inputs = Some(vec!["src/old.rs".into()]);
        base.gates[1].impact_inputs = Some(vec!["src/new.rs".into()]);
        let mut head = base.clone();
        head.gates[0].command.push("--changed".into());
        let retired = head.gates.remove(2);
        let mut fresh = retired.clone();
        fresh.id = "new-check".into();
        head.gates.push(fresh);
        let result = reconcile_obligations(
            &base,
            &head,
            &[
                ChangedPath {
                    kind: ChangeKind::Deleted,
                    path: "src/old.rs".into(),
                },
                ChangedPath {
                    kind: ChangeKind::Added,
                    path: "src/new.rs".into(),
                },
            ],
        );
        assert_eq!(
            result.added,
            BTreeSet::from([ObligationId::Gate("new-check".into())])
        );
        assert_eq!(
            result.removed,
            BTreeSet::from([ObligationId::Gate(retired.id)])
        );
        assert_eq!(result.surviving_affected.len(), 2);
        let changed_id = ObligationId::Gate(base.gates[0].id.clone());
        assert_eq!(
            result.registration_changed,
            BTreeSet::from([changed_id.clone()])
        );
        assert_ne!(
            obligation_registration_digest(&base, &changed_id).unwrap(),
            obligation_registration_digest(&head, &changed_id).unwrap(),
        );
        let required = BTreeSet::from([changed_id.clone()]);
        let mut receipts = [RetirementReceipt {
            candidate_revision: "old".into(),
            obligation: changed_id.clone(),
            registration_digest: obligation_registration_digest(&head, &changed_id)
                .unwrap()
                .unwrap(),
        }];
        assert_eq!(
            pending_retirement_receipts(&head, "new", &required, &receipts).unwrap(),
            required
        );
        receipts[0].candidate_revision = "new".into();
        assert!(
            pending_retirement_receipts(&head, "new", &required, &receipts)
                .unwrap()
                .is_empty()
        );

        let old = result.removed.first().unwrap().clone();
        let new = result.added.first().unwrap().clone();
        assert_eq!(
            result.retirement_checks(&BTreeMap::new()),
            Err(vec![old.clone()])
        );
        assert_eq!(
            result.retirement_checks(&BTreeMap::from([(old, new.clone())])),
            Ok(BTreeSet::from([new]))
        );
    }
}
