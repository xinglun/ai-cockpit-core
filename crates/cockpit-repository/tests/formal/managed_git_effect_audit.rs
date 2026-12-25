#[path = "../../src/managed_git_effect_audit/identity_rule.rs"]
mod identity_rule;
use identity_rule::{audit_receipt_identity_matches, audit_effect_from_wire_tag, audit_decision_from_wire_tag};
use vstd::prelude::*;

verus! {
proof fn read_acceptance_requires_exact_identity_and_known_version(
    version_known: bool,
    recorded: u128,
    requested: u128,
)
    ensures
        audit_receipt_identity_matches!(version_known, recorded, requested)
            <==> (version_known && recorded == requested),
        !audit_receipt_identity_matches!(false, recorded, requested),
        !audit_receipt_identity_matches!(version_known, recorded, requested)
            <==> (!version_known || recorded != requested),
{
}

proof fn receipt_wire_version_and_operation_identity_must_match(
    version: u8, supported_version: u8, recorded: u128, requested: u128,
)
    ensures
        audit_receipt_identity_matches!(version, supported_version, recorded, requested)
            <==> (version == supported_version && recorded == requested),
        version != supported_version ==> !audit_receipt_identity_matches!(version, supported_version, recorded, requested),
        recorded != requested ==> !audit_receipt_identity_matches!(version, supported_version, recorded, requested),
{
}

enum AuditedGitEffect { PublishOneRevision, ChangeDestinationConfiguration, ExportRepositoryHistory }

enum DecisionRecorded { UntrustedIntent, MissingAuthorization, ScopeMismatch, AuthorityUnverified, AuthorityChanged, Recorded, OutcomeUncertain }

fn audit_effect_wire_tag_maps_only_to_the_exact_effect(tag: u8) -> (effect: Option<AuditedGitEffect>)
    ensures
        effect == Some(AuditedGitEffect::PublishOneRevision) <==> tag == 1,
        effect == Some(AuditedGitEffect::ChangeDestinationConfiguration) <==> tag == 2,
        effect == Some(AuditedGitEffect::ExportRepositoryHistory) <==> tag == 3,
        effect.is_none() <==> (tag < 1 || tag > 3),
{
    audit_effect_from_wire_tag!(tag)
}

fn audit_decision_wire_tag_maps_only_to_the_exact_decision(tag: u8) -> (decision: Option<DecisionRecorded>)
    ensures
        decision == Some(DecisionRecorded::UntrustedIntent) <==> tag == 1,
        decision == Some(DecisionRecorded::MissingAuthorization) <==> tag == 2,
        decision == Some(DecisionRecorded::ScopeMismatch) <==> tag == 3,
        decision == Some(DecisionRecorded::AuthorityUnverified) <==> tag == 4,
        decision == Some(DecisionRecorded::AuthorityChanged) <==> tag == 5,
        decision == Some(DecisionRecorded::Recorded) <==> tag == 6,
        decision == Some(DecisionRecorded::OutcomeUncertain) <==> tag == 7,
        decision.is_none() <==> (tag < 1 || tag > 7),
{
    audit_decision_from_wire_tag!(tag)
}

#[cfg(cockpit_verus_negative)]
proof fn a_receipt_cannot_be_moved_to_another_operation() {
    assert(audit_receipt_identity_matches!(true, 1u128, 2u128));
}
}
