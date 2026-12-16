use super::{Digest, RuntimeRuleAttemptJournal, read_regular_cap_bounded, write_cap_immutable};
use cockpit_core::governance::parent_effect_budget::{
    ParentSlotFact, ParentSpendDecision, decide_parent_spend,
};
use serde::{Deserialize, Serialize};

const MAX_SLOT_BYTES: u64 = 1024;
const VERSION: u8 = 1;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ParentPublicationRecord {
    version: u8,
    repository: Digest,
    lineage: Digest,
    child_grant: Digest,
    operation: Digest,
    binding: Digest,
}

pub struct EnrolledParentPublication(ParentPublicationRecord);

impl EnrolledParentPublication {
    pub(crate) fn from_verified_managed_scope(
        repository: Digest,
        lineage: Digest,
        child_grant: Digest,
        operation: Digest,
        binding: Digest,
    ) -> Self {
        Self(ParentPublicationRecord {
            version: VERSION,
            repository,
            lineage,
            child_grant,
            operation,
            binding,
        })
    }
}

impl RuntimeRuleAttemptJournal<'_> {
    pub fn claim_parent_publication(
        &self,
        admission: Option<&EnrolledParentPublication>,
    ) -> ParentSpendDecision {
        let Some(admission) = admission else {
            return decide_parent_spend(false, ParentSlotFact::Unknown);
        };
        decide_parent_spend(true, self.claim_parent_slot(&admission.0))
    }

    fn claim_parent_slot(&self, target: &ParentPublicationRecord) -> ParentSlotFact {
        let Ok(key) = cockpit_protocol::digest_json(&(
            "cockpit/parent-single-publication/v1",
            &target.repository,
            &target.lineage,
        )) else {
            return ParentSlotFact::Unknown;
        };
        let Some(hash) = key.as_str().strip_prefix("sha256:") else {
            return ParentSlotFact::Unknown;
        };
        let marker = format!("parent-{hash}.attempt");
        let path = self.display.join(&marker);
        let Ok(bytes) = serde_json::to_vec(target) else {
            return ParentSlotFact::Unknown;
        };
        if bytes.len() as u64 > MAX_SLOT_BYTES {
            return ParentSlotFact::Unknown;
        }
        match write_cap_immutable(self.attempts, &marker, &path, &bytes) {
            Ok(0) => ParentSlotFact::InstalledHere,
            Ok(_) => ParentSlotFact::ExactExisting,
            Err(_) => {
                let Ok(current) =
                    read_regular_cap_bounded(self.attempts, &marker, &path, MAX_SLOT_BYTES)
                else {
                    return ParentSlotFact::Unknown;
                };
                let Ok(current) = serde_json::from_slice::<ParentPublicationRecord>(&current)
                else {
                    return ParentSlotFact::Unknown;
                };
                if current.version != VERSION
                    || current.repository != target.repository
                    || current.lineage != target.lineage
                {
                    return ParentSlotFact::Unknown;
                }
                if current == *target {
                    ParentSlotFact::ExactExisting
                } else {
                    ParentSlotFact::OtherOperation
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cap_std::{ambient_authority, fs::Dir};

    fn digest(label: &str) -> Digest {
        Digest::sha256_bytes(label.as_bytes())
    }

    fn enrolled(child: &str, op: &str) -> EnrolledParentPublication {
        EnrolledParentPublication(ParentPublicationRecord {
            version: VERSION,
            repository: digest("repository"),
            lineage: digest("approved-parent-budget"),
            child_grant: digest(child),
            operation: digest(op),
            binding: digest(&format!("exact-reviewed-{op}")),
        })
    }

    #[test]
    fn two_legitimate_children_share_one_durable_send_even_if_the_reply_is_lost() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("existing-journal");
        std::fs::create_dir(&path).unwrap();
        let parent = Dir::open_ambient_dir(&path, ambient_authority()).unwrap();
        let a = enrolled("valid-child-a", "operation-a");
        let b = enrolled("valid-child-b", "operation-b");
        let barrier = std::sync::Barrier::new(2);
        let receiver = root.path().join("synthetic-receiver");
        let (first, second) = std::thread::scope(|scope| {
            let run = |admission: &EnrolledParentPublication| {
                let local_handle = parent.try_clone().unwrap();
                let journal = RuntimeRuleAttemptJournal::new(&local_handle, &path);
                barrier.wait();
                let route = journal.claim_parent_publication(Some(admission));
                if route == ParentSpendDecision::InvokeOnce {
                    use std::io::Write;
                    let mut result = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&receiver)
                        .unwrap();
                    result
                        .write_all(admission.0.operation.as_str().as_bytes())
                        .unwrap();
                    result.sync_all().unwrap();
                }
                route
            };
            let left_admission = &a;
            let right_admission = &b;
            let left = scope.spawn(move || run(left_admission));
            let right = scope.spawn(move || run(right_admission));
            (left.join().unwrap(), right.join().unwrap())
        });
        use ParentSpendDecision::*;
        let accepted = match (first, second) {
            (InvokeOnce, Exhausted) => &a,
            (Exhausted, InvokeOnce) => &b,
            unexpected => panic!("{unexpected:?}"),
        };
        assert_eq!(
            std::fs::read(&receiver).unwrap(),
            accepted.0.operation.as_str().as_bytes()
        );
        drop(parent);
        let reopened = Dir::open_ambient_dir(&path, ambient_authority()).unwrap();
        let journal = RuntimeRuleAttemptJournal::new(&reopened, &path);
        assert_eq!(
            journal.claim_parent_publication(Some(accepted)),
            ObserveOnly
        );
        let replacement = enrolled("valid-replacement-child", "new-retry-operation");
        assert_eq!(
            journal.claim_parent_publication(Some(&replacement)),
            Exhausted
        );
        assert_eq!(journal.claim_parent_publication(None), NotEnrolled);
        assert_eq!(std::fs::read_dir(&path).unwrap().count(), 1);
        let marker = std::fs::read_dir(&path)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        std::fs::write(marker, b"untrusted imported receipt without authority").unwrap();
        assert_eq!(
            journal.claim_parent_publication(Some(accepted)),
            Unavailable
        );
        assert_eq!(
            std::fs::read(&receiver).unwrap(),
            accepted.0.operation.as_str().as_bytes()
        );
    }

    #[test]
    fn restart_before_any_receiver_call_still_keeps_the_irreversible_claim() {
        use ParentSpendDecision::*;
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        let open = || Dir::open_ambient_dir(path, ambient_authority()).unwrap();
        let first = enrolled("checked-first-child", "first-operation");
        let sibling = enrolled("checked-second-child", "second-operation");
        {
            let opened = open();
            let journal = RuntimeRuleAttemptJournal::new(&opened, path);
            assert_eq!(journal.claim_parent_publication(None), NotEnrolled);
            assert_eq!(std::fs::read_dir(path).unwrap().count(), 0);
            assert_eq!(journal.claim_parent_publication(Some(&first)), InvokeOnce);
        }
        let reopened = open();
        let journal = RuntimeRuleAttemptJournal::new(&reopened, path);
        assert_eq!(journal.claim_parent_publication(Some(&first)), ObserveOnly);
        assert_eq!(journal.claim_parent_publication(Some(&sibling)), Exhausted);

        let marker = std::fs::read_dir(path)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut imported = first.0.clone();
        imported.lineage = digest("not-this-approved-lineage");
        std::fs::write(&marker, serde_json::to_vec(&imported).unwrap()).unwrap();
        assert_eq!(journal.claim_parent_publication(Some(&first)), Unavailable);

        let marker_before = std::fs::read(&marker).unwrap();
        assert_eq!(journal.claim_parent_publication(None), NotEnrolled);
        assert_eq!(std::fs::read(&marker).unwrap(), marker_before);
    }
}
