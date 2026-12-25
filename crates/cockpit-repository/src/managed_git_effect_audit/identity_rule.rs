macro_rules! audit_receipt_identity_matches {
    ($version:expr, $supported_version:expr, $recorded:expr, $requested:expr $(,)?) => {
        audit_receipt_identity_matches!($version == $supported_version, $recorded, $requested)
    };
    ($version_known:expr, $recorded:expr, $requested:expr) => {
        $version_known && $recorded == $requested
    };
}

pub(super) use audit_receipt_identity_matches;

macro_rules! audit_effect_from_wire_tag {
    ($tag:expr) => {
        match $tag {
            1 => Some(AuditedGitEffect::PublishOneRevision),
            2 => Some(AuditedGitEffect::ChangeDestinationConfiguration),
            3 => Some(AuditedGitEffect::ExportRepositoryHistory),
            _ => None,
        }
    };
}
pub(super) use audit_effect_from_wire_tag;

macro_rules! audit_decision_from_wire_tag {
    ($tag:expr) => {
        match $tag {
            1 => Some(DecisionRecorded::UntrustedIntent),
            2 => Some(DecisionRecorded::MissingAuthorization),
            3 => Some(DecisionRecorded::ScopeMismatch),
            4 => Some(DecisionRecorded::AuthorityUnverified),
            5 => Some(DecisionRecorded::AuthorityChanged),
            6 => Some(DecisionRecorded::Recorded),
            7 => Some(DecisionRecorded::OutcomeUncertain),
            _ => None,
        }
    };
}
pub(super) use audit_decision_from_wire_tag;
