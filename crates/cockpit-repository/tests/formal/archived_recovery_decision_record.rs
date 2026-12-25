use vstd::prelude::*;

#[path = "../../src/task_authorization/archived_recovery_decision_rule.rs"]
mod rule;
use rule::{
    archived_approval_evidence_matches, archived_approval_expiry_in_window, archived_approval_is_live,
    archived_approval_policy_permits_recording, archived_decision_binding_is_valid,
    archived_decision_bytes_match, archived_withdrawal_is_bound,
};

verus! {
    type DigestBytes = Seq<u8>;
    type UnicodeText = Seq<u32>;

    enum DecisionKind {
        Approve,
        Revoke,
    }

    enum DecisionPolicy {
        LocalSelfDeclared,
        AuthenticatedOwnerRequired,
        ConfiguredEvidenceUnavailable,
        LocalDecisionNotConfigured,
    }

    struct Decision<Request> {
        schema_version: u32,
        request: Request,
        binding_digest: DigestBytes,
        decision: DecisionKind,
        recorded_by: UnicodeText,
        reason: UnicodeText,
        expires_at: Option<Seq<u8>>,
    }

    spec fn unicode_whitespace(value: u32) -> bool {
        9 <= value <= 13 || value == 0x20 || value == 0x85 || value == 0xa0
            || value == 0x1680 || 0x2000 <= value <= 0x200a
            || value == 0x2028 || value == 0x2029 || value == 0x202f
            || value == 0x205f || value == 0x3000
    }

    spec fn nonblank(value: UnicodeText) -> bool {
        exists|i: int| 0 <= i < value.len() && !unicode_whitespace(value[i])
    }

    spec fn trimmed_nonblank(value: &UnicodeText) -> bool { nonblank(*value) }
    spec fn same_digest(left: &DigestBytes, right: &DigestBytes) -> bool { *left == *right }
    spec fn same_bytes(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }

    proof fn exact_archived_decision_fields<Request>(
        decision: Decision<Request>, digest: DigestBytes,
    ) -> (valid: bool)
        ensures valid <==> (decision.schema_version == 1
            && decision.binding_digest == digest
            && nonblank(decision.recorded_by)
            && nonblank(decision.reason)),
    {
        archived_decision_binding_is_valid!(decision => digest, trimmed_nonblank, same_digest)
    }

    proof fn archived_approval_policy_and_expiry_are_exact(
        policy: DecisionPolicy, expires: int, sampled_lower: int, sampled_upper: int,
    ) {
        assert(archived_approval_policy_permits_recording!(
            policy => DecisionPolicy::LocalSelfDeclared
        ) <==> policy is LocalSelfDeclared);
        assert(archived_approval_expiry_in_window!(expires, sampled_lower, sampled_upper)
            <==> sampled_lower < expires <= sampled_upper);
        assert(!archived_approval_expiry_in_window!(sampled_lower, sampled_lower, sampled_upper));
    }

    proof fn archived_decision_record_binding<Request>(
        decision: Decision<Request>, current_digest: DigestBytes, policy: DecisionPolicy,
        parsed_expiry: Option<int>, sampled_lower: int, sampled_upper: int,
        withdrawn_path_present: bool, prior_approval_path_present: bool,
        published: Seq<u8>, expected: Seq<u8>,
    ) -> (recorded: bool)
        ensures recorded <==> (
            decision.schema_version == 1 && decision.binding_digest == current_digest
            && nonblank(decision.recorded_by) && nonblank(decision.reason)
            && (if decision.decision is Approve {
                policy is LocalSelfDeclared && !withdrawn_path_present && decision.expires_at.is_some()
                    && match parsed_expiry { Some(expiry) => sampled_lower < expiry <= sampled_upper, None => false }
            } else {
                decision.expires_at.is_none() && prior_approval_path_present
            })
            && published == expected
        ),
        decision.decision is Revoke && !prior_approval_path_present ==> !recorded,
    {
        archived_decision_binding_is_valid!(decision => current_digest, trimmed_nonblank, same_digest)
            && (match decision.decision {
                DecisionKind::Approve =>
                    archived_approval_policy_permits_recording!(policy => DecisionPolicy::LocalSelfDeclared)
                        && archived_approval_is_live!(withdrawn_path_present)
                        && decision.expires_at.is_some()
                        && match parsed_expiry {
                            Some(expiry) => archived_approval_expiry_in_window!(expiry, sampled_lower, sampled_upper),
                            None => false,
                        },
                DecisionKind::Revoke =>
                    archived_withdrawal_is_bound!(decision.expires_at => prior_approval_path_present),
            })
            && archived_decision_bytes_match!(published, expected, same_bytes)
    }

    struct ApprovalEvidence<Binding> {
        schema: Option<u64>,
        binding: Binding,
        digest: Option<DigestBytes>,
        decision: Option<Seq<u8>>,
        provenance: Option<Seq<u8>>,
        owner_verified: Option<bool>,
        recorder: Option<UnicodeText>,
        reason: Option<UnicodeText>,
        expiry: Option<int>,
    }

    spec fn approve_tag() -> Seq<u8> { seq![b'a', b'p', b'p', b'r', b'o', b'v', b'e'] }
    spec fn local_provenance() -> Seq<u8> {
        seq![b'l',b'o',b'c',b'a',b'l',b'_',b's',b'e',b'l',b'f',b'_',b'd',b'e',b'c',b'l',b'a',b'r',b'e',b'd']
    }

    spec fn optional_nonblank(value: Option<UnicodeText>) -> bool {
        match value { Some(text) => nonblank(text), None => false }
    }

    spec fn future_expiry(value: Option<int>, admitted_at: int) -> bool {
        match value { Some(expiry) => expiry > admitted_at, None => false }
    }

    proof fn archived_approval_readback_requires_exact_evidence_and_binding<Binding>(
        receipt: ApprovalEvidence<Binding>, expected_binding: Binding,
        expected_digest: DigestBytes, admitted_at: int,
    ) -> (accepted: bool)
        ensures accepted <==> (
            receipt.binding == expected_binding && receipt.schema == Some(1)
            && receipt.digest == Some(expected_digest) && receipt.decision == Some(approve_tag())
            && receipt.provenance == Some(local_provenance()) && receipt.owner_verified == Some(false)
            && optional_nonblank(receipt.recorder) && optional_nonblank(receipt.reason)
            && future_expiry(receipt.expiry, admitted_at)
        ),
    {
        receipt.binding == expected_binding
            && archived_approval_evidence_matches!(
                receipt.schema, receipt.digest => expected_digest,
                receipt.decision => approve_tag(), receipt.provenance => local_provenance(),
                receipt.owner_verified, receipt.recorder, receipt.reason,
                receipt.expiry, admitted_at, nonblank, same_bytes
            )
    }

    spec fn sample_approval(
        recorder: Option<UnicodeText>, reason: Option<UnicodeText>,
    ) -> ApprovalEvidence<Seq<u8>> {
        ApprovalEvidence {
            schema: Some(1), binding: seq![1u8, 2u8], digest: Some(seq![3u8, 4u8]),
            decision: Some(approve_tag()), provenance: Some(local_provenance()),
            owner_verified: Some(false), recorder, reason, expiry: Some(100),
        }
    }

    proof fn known_unicode_blank_text_and_missing_fields_are_rejected() {
        let blank_text = seq![0x20u32, 0x2003u32, 0x0au32];
        assert forall|i: int| 0 <= i < blank_text.len() implies unicode_whitespace(blank_text[i]) by {
            assert(i == 0 || i == 1 || i == 2);
        }
        assert(!nonblank(blank_text));
        let informative = Some(seq![0x41u32]);
        let missing = archived_approval_readback_requires_exact_evidence_and_binding(
            sample_approval(None, informative), seq![1u8,2u8], seq![3u8,4u8], 90,
        );
        let blank = archived_approval_readback_requires_exact_evidence_and_binding(
            sample_approval(informative, Some(blank_text)), seq![1u8,2u8], seq![3u8,4u8], 90,
        );
        assert(!missing && !blank);
    }

    #[cfg(cockpit_verus_negative_missing_archived_approval_evidence)]
    proof fn missing_or_unicode_blank_approval_evidence_cannot_be_admitted() {
        let informative = Some(seq![0x41u32]);
        let missing = archived_approval_readback_requires_exact_evidence_and_binding(
            sample_approval(None, informative), seq![1u8,2u8], seq![3u8,4u8], 90,
        );
        let blank = archived_approval_readback_requires_exact_evidence_and_binding(
            sample_approval(informative, Some(seq![0x20u32, 0x2003u32, 0x0au32])),
            seq![1u8,2u8], seq![3u8,4u8], 90,
        );
        assert(missing || blank);
    }

    #[cfg(cockpit_verus_negative_archived_approval_substituted_binding)]
    proof fn substituted_whole_approval_binding_cannot_be_admitted() {
        let informative = Some(seq![0x41u32]);
        let accepted = archived_approval_readback_requires_exact_evidence_and_binding(
            sample_approval(informative, informative), seq![1u8,9u8], seq![3u8,4u8], 90,
        );
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn withdrawal_without_exact_approval_must_not_be_recorded() {
        let decision = Decision {
            schema_version: 1, request: seq![1u8, 2u8], binding_digest: seq![3u8,4u8],
            decision: DecisionKind::Revoke, recorded_by: seq![0x41u32], reason: seq![0x42u32],
            expires_at: None,
        };
        let recorded = archived_decision_record_binding(
            decision, seq![3u8,4u8], DecisionPolicy::LocalSelfDeclared,
            None, 0, 100, false, false, seq![5u8], seq![5u8],
        );
        assert(recorded);
    }
}
