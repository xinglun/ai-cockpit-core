use crate::governance::audit::{
    AuditedGitEffect, BoundGitEffectAuditPort, DecisionRecorded, GitEffectAuditError,
    GitEffectAuditPort, GitEffectAuditReceipt, OperationId, RecordOutcome,
};
use crate::{
    ObserverError,
    evidence_store::{
        create_and_open_cap_directory, open_optional_cap_directory_nofollow, sync_cap_directory,
        write_cap_immutable,
    },
    legacy_closeout_source::read_regular_cap_bounded,
};
use cap_std::fs::Dir;
use cockpit_core::Digest;
use std::{io::ErrorKind, path::Path};

mod identity_rule;
use identity_rule::audit_receipt_identity_matches;

const STORE_NAME: &str = "managed-git-effect-audit";
const ATTEMPTS_NAME: &str = "managed-git-effect-attempts";
const WIRE_VERSION: u8 = 1;
const ENTRY_BYTES: usize = 19;
const BOUND_RECEIPTS_NAME: &str = "managed-git-effect-external-receipts";
const BOUND_MARKER_VERSION: u8 = 2;
const SHA256_TEXT_BYTES: usize = 71;
const BOUND_MARKER_BYTES: usize = 1 + 16 + SHA256_TEXT_BYTES;
const BOUND_RECEIPT_BYTES: usize = BOUND_MARKER_BYTES + SHA256_TEXT_BYTES;

fn encode(receipt: GitEffectAuditReceipt) -> [u8; ENTRY_BYTES] {
    let mut bytes = [0; ENTRY_BYTES];
    bytes[0] = WIRE_VERSION;
    bytes[1..17].copy_from_slice(&receipt.operation().as_number().to_be_bytes());
    bytes[17] = receipt.effect() as u8;
    bytes[18] = receipt.decision() as u8;
    bytes
}

fn decode(expected: OperationId, bytes: &[u8]) -> Option<GitEffectAuditReceipt> {
    let [version, identity @ .., effect, decision]: [u8; ENTRY_BYTES] = bytes.try_into().ok()?;
    if !audit_receipt_identity_matches!(
        version == WIRE_VERSION,
        u128::from_be_bytes(identity),
        expected.as_number()
    ) {
        return None;
    }
    let effect = match effect {
        1 => AuditedGitEffect::PublishOneRevision,
        2 => AuditedGitEffect::ChangeDestinationConfiguration,
        3 => AuditedGitEffect::ExportRepositoryHistory,
        _ => return None,
    };
    let decision = match decision {
        1 => DecisionRecorded::UntrustedIntent,
        2 => DecisionRecorded::MissingAuthorization,
        3 => DecisionRecorded::ScopeMismatch,
        4 => DecisionRecorded::AuthorityUnverified,
        5 => DecisionRecorded::AuthorityChanged,
        6 => DecisionRecorded::Recorded,
        7 => DecisionRecorded::OutcomeUncertain,
        _ => return None,
    };
    Some(GitEffectAuditReceipt::new(expected, effect, decision))
}

fn leaf(operation: OperationId) -> String {
    format!("{:032x}.receipt", operation.as_number())
}

pub struct ManagedGitEffectAudit<'a> {
    private_directory: &'a Dir,
    private_display: &'a Path,
}

impl<'a> ManagedGitEffectAudit<'a> {
    pub fn new(private_directory: &'a Dir, private_display: &'a Path) -> Self {
        Self {
            private_directory,
            private_display,
        }
    }

    fn install(
        &self,
        store: &str,
        receipt: GitEffectAuditReceipt,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        self.install_bytes(store, receipt.operation(), &encode(receipt))
    }

    fn install_bytes(
        &self,
        store: &str,
        operation: OperationId,
        bytes: &[u8],
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        let display = self.private_display.join(store);
        let directory = create_and_open_cap_directory(self.private_directory, store, &display)
            .map_err(|_| GitEffectAuditError::StoreUnavailable)?;
        let name = leaf(operation);
        let deduplicated = write_cap_immutable(&directory, &name, &display.join(&name), bytes)
            .map_err(audit_error)?;
        sync_cap_directory(self.private_directory, self.private_display).map_err(audit_error)?;
        Ok(if deduplicated == 0 {
            RecordOutcome::Installed
        } else {
            RecordOutcome::AlreadyRecorded
        })
    }

    pub fn read(
        &self,
        operation: OperationId,
    ) -> Result<Option<GitEffectAuditReceipt>, GitEffectAuditError> {
        self.read_bytes(STORE_NAME, operation, ENTRY_BYTES)?
            .map(|bytes| {
                decode(operation, &bytes).ok_or(GitEffectAuditError::ConflictingOrInvalidRecord)
            })
            .transpose()
    }

    fn read_bytes(
        &self,
        store: &str,
        operation: OperationId,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, GitEffectAuditError> {
        let display = self.private_display.join(store);
        let Some(directory) =
            open_optional_cap_directory_nofollow(self.private_directory, store, &display)
                .map_err(|_| GitEffectAuditError::StoreUnavailable)?
        else {
            return Ok(None);
        };
        let name = leaf(operation);
        match read_regular_cap_bounded(&directory, &name, &display.join(&name), limit as u64) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ObserverError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
                Ok(None)
            }
            Err(error) => Err(audit_error(error)),
        }
    }
}

fn audit_error(error: ObserverError) -> GitEffectAuditError {
    match error {
        ObserverError::State { .. } => GitEffectAuditError::ConflictingOrInvalidRecord,
        _ => GitEffectAuditError::StoreUnavailable,
    }
}

impl GitEffectAuditPort for ManagedGitEffectAudit<'_> {
    fn record(&self, receipt: GitEffectAuditReceipt) -> Result<RecordOutcome, GitEffectAuditError> {
        self.install(STORE_NAME, receipt)
    }

    fn claim(
        &self,
        operation: OperationId,
        effect: AuditedGitEffect,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        let marker =
            GitEffectAuditReceipt::new(operation, effect, DecisionRecorded::OutcomeUncertain);
        self.install(ATTEMPTS_NAME, marker)
    }
}

fn marker(operation: OperationId, binding: &Digest) -> Result<Vec<u8>, GitEffectAuditError> {
    let text = binding.as_str();
    text.parse::<Digest>()
        .map_err(|_| GitEffectAuditError::ConflictingOrInvalidRecord)?;
    let mut bytes = Vec::with_capacity(BOUND_MARKER_BYTES);
    bytes.push(BOUND_MARKER_VERSION);
    bytes.extend_from_slice(&operation.as_number().to_be_bytes());
    bytes.extend_from_slice(text.as_bytes());
    Ok(bytes)
}

impl BoundGitEffectAuditPort for ManagedGitEffectAudit<'_> {
    fn claim_bound(
        &self,
        operation: OperationId,
        binding: &Digest,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        if self
            .read_bytes(STORE_NAME, operation, ENTRY_BYTES)?
            .is_some()
            || (self
                .read_bytes(BOUND_RECEIPTS_NAME, operation, BOUND_RECEIPT_BYTES)?
                .is_some()
                && self
                    .read_bytes(ATTEMPTS_NAME, operation, BOUND_MARKER_BYTES)?
                    .is_none())
        {
            return Err(GitEffectAuditError::ConflictingOrInvalidRecord);
        }
        self.install_bytes(ATTEMPTS_NAME, operation, &marker(operation, binding)?)
    }

    fn read_bound_receipt(
        &self,
        operation: OperationId,
        binding: &Digest,
    ) -> Result<Option<Digest>, GitEffectAuditError> {
        let expected = marker(operation, binding)?;
        if self
            .read_bytes(ATTEMPTS_NAME, operation, BOUND_MARKER_BYTES)?
            .as_deref()
            != Some(expected.as_slice())
        {
            return Err(GitEffectAuditError::ConflictingOrInvalidRecord);
        }
        let Some(bytes) = self.read_bytes(BOUND_RECEIPTS_NAME, operation, BOUND_RECEIPT_BYTES)?
        else {
            return Ok(None);
        };
        bytes
            .strip_prefix(expected.as_slice())
            .and_then(|text| std::str::from_utf8(text).ok())
            .and_then(|text| text.parse().ok())
            .map(Some)
            .ok_or(GitEffectAuditError::ConflictingOrInvalidRecord)
    }

    fn record_bound_receipt(
        &self,
        operation: OperationId,
        binding: &Digest,
        evidence: &Digest,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        self.read_bound_receipt(operation, binding)?;
        let evidence = evidence.as_str();
        evidence
            .parse::<Digest>()
            .map_err(|_| GitEffectAuditError::ConflictingOrInvalidRecord)?;
        let mut bytes = marker(operation, binding)?;
        bytes.extend_from_slice(evidence.as_bytes());
        self.install_bytes(BOUND_RECEIPTS_NAME, operation, &bytes)
    }
}

mod object_terminal;
