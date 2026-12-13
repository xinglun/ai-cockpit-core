use super::{
    ATTEMPTS_NAME, BOUND_MARKER_BYTES, Digest, GitEffectAuditError, ManagedGitEffectAudit,
    OperationId, RecordOutcome, SHA256_TEXT_BYTES, marker,
};
use crate::governance::managed_project_effect::{
    ManagedObjectEffectJournalPort, ObjectEffectTerminal,
};

const TERMINALS_NAME: &str = "managed-object-effect-terminals-v1";
const MAX_TERMINAL_BYTES: usize = BOUND_MARKER_BYTES + 1 + SHA256_TEXT_BYTES;

impl ManagedObjectEffectJournalPort for ManagedGitEffectAudit<'_> {
    fn read_object_effect_terminal(
        &self,
        attempt: OperationId,
        binding: &Digest,
    ) -> Result<Option<ObjectEffectTerminal>, GitEffectAuditError> {
        let expected = marker(attempt, binding)?;
        if self
            .read_bytes(ATTEMPTS_NAME, attempt, BOUND_MARKER_BYTES)?
            .as_deref()
            != Some(expected.as_slice())
        {
            return Err(GitEffectAuditError::ConflictingOrInvalidRecord);
        }
        let Some(bytes) = self.read_bytes(TERMINALS_NAME, attempt, MAX_TERMINAL_BYTES)? else {
            return Ok(None);
        };
        let terminal = match bytes.strip_prefix(expected.as_slice()) {
            Some([1]) => Some(ObjectEffectTerminal::RejectedAtCommit),
            Some([2, bytes @ ..]) => std::str::from_utf8(bytes)
                .ok()
                .and_then(|text| text.parse().ok())
                .map(|evidence| ObjectEffectTerminal::Recorded { evidence }),
            _ => None,
        };
        terminal
            .map(Some)
            .ok_or(GitEffectAuditError::ConflictingOrInvalidRecord)
    }

    fn record_object_effect_terminal(
        &self,
        attempt: OperationId,
        binding: &Digest,
        terminal: &ObjectEffectTerminal,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        self.read_object_effect_terminal(attempt, binding)?;
        let mut bytes = marker(attempt, binding)?;
        match terminal {
            ObjectEffectTerminal::RejectedAtCommit => bytes.push(1),
            ObjectEffectTerminal::Recorded { evidence } => {
                bytes.push(2);
                let evidence = evidence.as_str();
                evidence
                    .parse::<Digest>()
                    .map_err(|_| GitEffectAuditError::ConflictingOrInvalidRecord)?;
                bytes.extend_from_slice(evidence.as_bytes());
            }
        }
        self.install_bytes(TERMINALS_NAME, attempt, &bytes)
    }
}
