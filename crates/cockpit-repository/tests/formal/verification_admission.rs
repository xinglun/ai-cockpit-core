use vstd::prelude::*;

#[path = "../../src/verification_admission_rule.rs"]
mod rule;

use rule::{
    exact_verification_attempt_matches, verification_admission_binding_matches,
    verification_admission_not_revoked, verification_revocation_checkpoint_matches,
};

verus! {
    struct Admission {
        repository_id: Seq<u8>,
        work_item_id: Seq<u8>,
        contract_digest: Seq<u8>,
        snapshot_digest: Seq<u8>,
        observed_changed_paths: Seq<Seq<u8>>,
        plan_digest: Seq<u8>,
        attempt_id: Seq<u8>,
        receipt_digest: Seq<u8>,
        action: Seq<u8>,
    }

    struct Caller {
        actor: Seq<u32>,
        authority_source: Seq<u32>,
    }

    struct Attestation {
        issuer: Seq<u8>,
        binding: Admission,
        caller: Caller,
        admitted_at: i64,
    }

    struct Trust {
        issuer: Seq<u8>,
        repository_id: Seq<u8>,
        minimum_revocation_version: u64,
        revocation_checkpoint: Seq<u8>,
    }

    struct Revocations {
        issuer: Seq<u8>,
        version: u64,
        valid_from: i64,
        valid_until: i64,
        revoked_attempts: Set<Seq<u8>>,
        revoked_callers: Set<Seq<u32>>,
    }

    spec fn exact_value_eq<T>(left: &T, right: &T) -> bool {
        *left == *right
    }

    spec fn whitespace(codepoint: u32) -> bool {
        (9 <= codepoint <= 13) || codepoint == 32 || codepoint == 133
            || codepoint == 160 || codepoint == 5760 || (8192 <= codepoint <= 8202)
            || codepoint == 8232 || codepoint == 8233 || codepoint == 8239
            || codepoint == 8287 || codepoint == 12288
    }

    spec fn nonblank(value: &Seq<u32>) -> bool {
        exists|i: int| 0 <= i < value.len() && !whitespace(#[trigger] value[i])
    }

    spec fn attempt_contains(values: &Set<Seq<u8>>, attempt: &Seq<u8>) -> bool {
        values.contains(*attempt)
    }

    spec fn caller_contains(values: &Set<Seq<u32>>, actor: &Seq<u32>) -> bool {
        values.contains(*actor)
    }

    proof fn exact_verification_binding_requires_all_fields_and_current_trusted_subject(
        proof: &Attestation, expected: &Admission, trust: &Trust, now: i64,
    )
        ensures
            verification_admission_binding_matches!(proof, expected, trust, now, seq![114u8, 117u8, 110u8, 95u8, 118u8, 101u8, 114u8, 105u8, 102u8, 105u8, 99u8, 97u8, 116u8, 105u8, 111u8, 110u8], nonblank, exact_value_eq)
                <==> (proof.binding == *expected
                    && expected.action == seq![114u8, 117u8, 110u8, 95u8, 118u8, 101u8, 114u8, 105u8, 102u8, 105u8, 99u8, 97u8, 116u8, 105u8, 111u8, 110u8]
                    && proof.issuer == trust.issuer
                    && expected.repository_id == trust.repository_id
                    && nonblank(&proof.caller.actor) && nonblank(&proof.caller.authority_source)
                    && 0 < proof.admitted_at <= now),
    {}

    proof fn checkpoint_requires_exact_issuer_version_digest_signature_and_half_open_time(
        list: &Revocations, trust: &Trust, checkpoint: Seq<u8>, signature_valid: bool, now: i64,
    )
        ensures
            verification_revocation_checkpoint_matches!(list, trust, checkpoint, signature_valid, now, exact_value_eq)
                <==> (list.issuer == trust.issuer
                    && list.version > 0 && list.version >= trust.minimum_revocation_version
                    && checkpoint == trust.revocation_checkpoint && signature_valid
                    && list.valid_from <= now < list.valid_until),
    {}

    proof fn verification_admission_rejects_every_revoked_attempt_or_actor(
        list: &Revocations, expected: &Admission, proof: &Attestation,
    )
        ensures
            verification_admission_not_revoked!(list, expected, proof, attempt_contains, caller_contains)
                <==> (!list.revoked_attempts.contains(expected.attempt_id)
                    && !list.revoked_callers.contains(proof.caller.actor)),
    {}

    proof fn immutable_verification_attempt_requires_exact_digest_success_receipt_and_subject(
        computed: Option<Seq<u8>>, supplied: Seq<u8>, kind: Seq<u8>, state: Seq<u8>, passed: bool,
        receipt: Seq<u8>, expected_receipt: Seq<u8>,
        fields: (Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>), expected_fields: (Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>),
    )
        ensures
            exact_verification_attempt_matches!(
                computed => Some(supplied), kind => seq![118u8, 101u8, 114u8, 105u8, 102u8, 105u8, 99u8, 97u8, 116u8, 105u8, 111u8, 110u8, 95u8, 97u8, 116u8, 116u8, 101u8, 109u8, 112u8, 116u8], state => seq![101u8, 120u8, 101u8, 99u8, 117u8, 116u8, 105u8, 111u8, 110u8, 95u8, 99u8, 111u8, 109u8, 112u8, 108u8, 101u8, 116u8, 101u8, 100u8],
                passed, receipt => expected_receipt, fields => expected_fields, exact_value_eq
            ) <==> (computed == Some(supplied) && kind == seq![118u8, 101u8, 114u8, 105u8, 102u8, 105u8, 99u8, 97u8, 116u8, 105u8, 111u8, 110u8, 95u8, 97u8, 116u8, 116u8, 101u8, 109u8, 112u8, 116u8] && state == seq![101u8, 120u8, 101u8, 99u8, 117u8, 116u8, 105u8, 111u8, 110u8, 95u8, 99u8, 111u8, 109u8, 112u8, 108u8, 101u8, 116u8, 101u8, 100u8] && passed
                && receipt == expected_receipt && fields == expected_fields),
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn changed_path_cannot_use_original_admission(
        proof: &Attestation, expected: &Admission, trust: &Trust, now: i64,
    ) {
        if proof.binding.observed_changed_paths != expected.observed_changed_paths {
            let admitted = verification_admission_binding_matches!(proof, expected, trust, now, seq![114u8, 117u8, 110u8, 95u8, 118u8, 101u8, 114u8, 105u8, 102u8, 105u8, 99u8, 97u8, 116u8, 105u8, 111u8, 110u8], nonblank, exact_value_eq);
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_revocation_checkpoint)]
    proof fn expired_checkpoint_cannot_authorize(
        list: &Revocations, trust: &Trust, checkpoint: Seq<u8>,
    ) {
        let accepted = verification_revocation_checkpoint_matches!(
            list, trust, checkpoint, true, list.valid_until, exact_value_eq
        );
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative_revoked_actor)]
    proof fn revoked_actor_cannot_replay_admission(
        list: &Revocations, expected: &Admission, proof: &Attestation,
    ) {
        if list.revoked_callers.contains(proof.caller.actor) {
            let admitted = verification_admission_not_revoked!(
                list, expected, proof, attempt_contains, caller_contains
            );
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_attempt_subject)]
    proof fn different_attempt_subject_cannot_reuse_receipt(
        digest: Seq<u8>, receipt: Seq<u8>, fields: (Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>),
        expected_fields: (Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>, Seq<u8>),
    ) {
        if fields != expected_fields {
            let admitted = exact_verification_attempt_matches!(
                Some(digest) => Some(digest), seq![118u8, 101u8, 114u8, 105u8, 102u8, 105u8, 99u8, 97u8, 116u8, 105u8, 111u8, 110u8, 95u8, 97u8, 116u8, 116u8, 101u8, 109u8, 112u8, 116u8] => seq![118u8, 101u8, 114u8, 105u8, 102u8, 105u8, 99u8, 97u8, 116u8, 105u8, 111u8, 110u8, 95u8, 97u8, 116u8, 116u8, 101u8, 109u8, 112u8, 116u8], seq![101u8, 120u8, 101u8, 99u8, 117u8, 116u8, 105u8, 111u8, 110u8, 95u8, 99u8, 111u8, 109u8, 112u8, 108u8, 101u8, 116u8, 101u8, 100u8] => seq![101u8, 120u8, 101u8, 99u8, 117u8, 116u8, 105u8, 111u8, 110u8, 95u8, 99u8, 111u8, 109u8, 112u8, 108u8, 101u8, 116u8, 101u8, 100u8],
                true, receipt => receipt, fields => expected_fields, exact_value_eq
            );
            assert(admitted);
        }
    }
}

fn main() {}
