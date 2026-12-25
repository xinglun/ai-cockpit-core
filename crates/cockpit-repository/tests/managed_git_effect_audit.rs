use cap_std::{ambient_authority, fs::Dir};
use cockpit_repository::governance::audit::{
    AuditedGitEffect, DecisionRecorded, GitEffectAuditError, GitEffectAuditPort,
    GitEffectAuditReceipt, OperationId, RecordOutcome,
};
use cockpit_repository::managed_git_effect_audit::ManagedGitEffectAudit;
use std::num::NonZeroU128;

fn id(value: u128) -> OperationId {
    OperationId::new(NonZeroU128::new(value).unwrap())
}

fn receipt(id: OperationId, decision: DecisionRecorded) -> GitEffectAuditReceipt {
    GitEffectAuditReceipt::new(id, AuditedGitEffect::PublishOneRevision, decision)
}

#[test]
fn reads_never_create_records_or_directories_and_writes_deduplicate() {
    let temp = tempfile::tempdir().unwrap();
    let dir = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
    let audit = ManagedGitEffectAudit::new(&dir, temp.path());
    let operation = id(1);
    let first = receipt(operation, DecisionRecorded::MissingAuthorization);
    assert_eq!(audit.read(operation), Ok(None));
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    assert_eq!(audit.record(first), Ok(RecordOutcome::Installed));
    assert_eq!(audit.record(first), Ok(RecordOutcome::AlreadyRecorded));
    assert_eq!(audit.read(operation), Ok(Some(first)));
    assert_eq!(
        audit.record(receipt(operation, DecisionRecorded::Recorded)),
        Err(GitEffectAuditError::ConflictingOrInvalidRecord)
    );
    assert_eq!(audit.read(operation), Ok(Some(first)));
}

#[test]
fn store_uses_bounded_typed_record_and_disallows_wrong_file_identity() {
    let temp = tempfile::tempdir().unwrap();
    let dir = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
    let audit = ManagedGitEffectAudit::new(&dir, temp.path());
    for n in [1, 2] {
        audit
            .record(receipt(id(n), DecisionRecorded::OutcomeUncertain))
            .unwrap();
    }
    let storage = temp.path().join("managed-git-effect-audit");
    let first = storage.join(format!("{:032x}.receipt", 1));
    let second = storage.join(format!("{:032x}.receipt", 2));
    let encoded = std::fs::read(&first).unwrap();
    assert_eq!(encoded.len(), 19);
    let mut unknown_version = encoded.clone();
    unknown_version[0] = 0;
    std::fs::write(&first, unknown_version).unwrap();
    assert_eq!(
        audit.read(id(1)),
        Err(GitEffectAuditError::ConflictingOrInvalidRecord)
    );
    for index in [17, 18] {
        for invalid in [0, 255] {
            let mut unknown_tag = encoded.clone();
            unknown_tag[index] = invalid;
            std::fs::write(&first, unknown_tag).unwrap();
            assert_eq!(
                audit.read(id(1)),
                Err(GitEffectAuditError::ConflictingOrInvalidRecord)
            );
        }
    }
    std::fs::write(&first, &encoded).unwrap();
    assert_eq!(
        audit.read(id(1)),
        Ok(Some(receipt(id(1), DecisionRecorded::OutcomeUncertain)))
    );
    std::fs::copy(&first, &second).unwrap();
    assert_eq!(
        audit.read(id(2)),
        Err(GitEffectAuditError::ConflictingOrInvalidRecord)
    );
    std::fs::write(&first, vec![0; 4096]).unwrap();
    assert_eq!(
        audit.read(id(1)),
        Err(GitEffectAuditError::ConflictingOrInvalidRecord)
    );
}

#[cfg(unix)]
#[test]
fn symlinked_store_cannot_create_or_read_outside_the_private_directory() {
    let temp = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let dir = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
    std::os::unix::fs::symlink(other.path(), temp.path().join("managed-git-effect-audit")).unwrap();
    let audit = ManagedGitEffectAudit::new(&dir, temp.path());
    assert!(audit.read(id(1)).is_err());
    assert!(
        audit
            .record(receipt(id(1), DecisionRecorded::Recorded))
            .is_err()
    );
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
}

#[test]
fn operation_claim_is_atomic_for_competing_same_kind_bindings() {
    use cockpit_core::Digest;
    use cockpit_repository::governance::audit::BoundGitEffectAuditPort;

    let temp = tempfile::tempdir().unwrap();
    let dir = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
    let audit = ManagedGitEffectAudit::new(&dir, temp.path());
    let operation = id(1);
    let left = Digest::sha256_bytes(b"typed effect at target A");
    let right = Digest::sha256_bytes(b"typed effect at target B");
    let ready = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let one = scope.spawn(|| {
            ready.wait();
            audit.claim_bound(operation, &left)
        });
        let two = scope.spawn(|| {
            ready.wait();
            audit.claim_bound(operation, &right)
        });
        (one.join().unwrap(), two.join().unwrap())
    });
    let (selected, denied) = match results {
        (Ok(RecordOutcome::Installed), Err(GitEffectAuditError::ConflictingOrInvalidRecord)) => {
            (left, right)
        }
        (Err(GitEffectAuditError::ConflictingOrInvalidRecord), Ok(RecordOutcome::Installed)) => {
            (right, left)
        }
        other => panic!("expected exactly one claim: {other:?}"),
    };
    let evidence = Digest::sha256_bytes(b"independent result");
    assert_eq!(
        audit.claim_bound(operation, &selected),
        Ok(RecordOutcome::AlreadyRecorded)
    );
    assert_eq!(
        audit.record_bound_receipt(operation, &denied, &evidence),
        Err(GitEffectAuditError::ConflictingOrInvalidRecord)
    );
    assert_eq!(
        audit.record_bound_receipt(operation, &selected, &evidence),
        Ok(RecordOutcome::Installed)
    );
    assert_eq!(
        audit.read_bound_receipt(operation, &denied),
        Err(GitEffectAuditError::ConflictingOrInvalidRecord)
    );
    assert_eq!(
        audit.read_bound_receipt(operation, &selected),
        Ok(Some(evidence))
    );
}
