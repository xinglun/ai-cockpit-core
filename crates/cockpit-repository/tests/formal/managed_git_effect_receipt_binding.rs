use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/managed_git_effect/boundary_rule.rs"]
mod rule;
use rule::exact_external_receipt;

verus! {
    fn receipt_requires_operation_and_exact_binding(
        operation_matches: bool, binding_matches: bool,
    ) -> (matched: bool)
        ensures matched <==> operation_matches && binding_matches,
    {
        exact_external_receipt!(operation_matches, binding_matches)
    }

    fn receipt_compares_actual_operation_and_binding_values(
        operation: u128, observed_operation: u128, binding: &str, observed_binding: &str,
    ) -> (matched: bool)
        ensures
            matched <==> (operation == observed_operation && binding@ == observed_binding@),
            operation != observed_operation ==> !matched,
            binding@ != observed_binding@ ==> !matched,
    {
        exact_external_receipt!(operation, observed_operation, binding, observed_binding)
    }

    spec fn lower_hex_digit(character: char) -> bool {
        ('0' <= character <= '9') || ('a' <= character <= 'f')
    }

    spec fn canonical_sha256_text(text: Seq<char>) -> bool {
        text.len() == 71
            && text[0] == 's' && text[1] == 'h' && text[2] == 'a'
            && text[3] == '2' && text[4] == '5' && text[5] == '6' && text[6] == ':'
            && forall |i: int| 7 <= i < text.len() ==> lower_hex_digit(#[trigger] text[i])
    }

    fn canonical_evidence_text(value: &str) -> (valid: bool)
        ensures valid <==> canonical_sha256_text(value@),
    {
        let text = value.chars().collect::<Vec<char>>();
        if text.len() != 71 { return false; }
        if text[0] != 's' || text[1] != 'h' || text[2] != 'a'
            || text[3] != '2' || text[4] != '5' || text[5] != '6' || text[6] != ':' {
            return false;
        }
        let mut index = 7;
        while index < text.len()
            invariant
                text@ == value@,
                text.len() == 71, 7 <= index <= 71,
                text@[0] == 's' && text@[1] == 'h' && text@[2] == 'a'
                    && text@[3] == '2' && text@[4] == '5' && text@[5] == '6' && text@[6] == ':',
                forall |i: int| 7 <= i < index ==> lower_hex_digit(#[trigger] text@[i]),
            decreases text.len() - index,
        {
            let character = text[index];
            if !('0' <= character && character <= '9' || 'a' <= character && character <= 'f') {
                return false;
            }
            index += 1;
        }
        true
    }

    struct IndependentGitEffectReceipt<'a> {
        operation: u128,
        binding: &'a str,
        verified_evidence: &'a str,
    }

    fn exact_observed_receipt_returns_only_matching_canonical_evidence<'a>(
        operation: u128, binding: &str, observed: Option<&IndependentGitEffectReceipt<'a>>,
    ) -> (evidence: Option<&'a str>)
        ensures
            evidence.is_some() <==> observed.is_some()
                && observed.unwrap().operation == operation
                && observed.unwrap().binding@ == binding@
                && canonical_sha256_text(observed.unwrap().verified_evidence@),
            evidence.is_some() ==> evidence.unwrap()@ == observed.unwrap().verified_evidence@,
    {
        match observed {
            Some(observed) => {
                if exact_external_receipt!(operation, observed.operation, binding, observed.binding)
                    && canonical_evidence_text(observed.verified_evidence) {
                    Some(observed.verified_evidence)
                } else {
                    None
                }
            }
            None => None,
        }
    }

    #[cfg(cockpit_verus_negative_wrong_external_operation)]
    fn another_operation_cannot_supply_the_exact_binding_receipt() {
        let matched = receipt_compares_actual_operation_and_binding_values(
            71, 72,
            "sha256:1111111111111111111111111111111111111111111111111111111111111111",
            "sha256:1111111111111111111111111111111111111111111111111111111111111111",
        );
        proof { assert(!matched); assert(matched); }
    }

    #[cfg(cockpit_verus_negative_wrong_external_binding)]
    fn another_binding_cannot_supply_the_exact_operation_receipt() {
        let matched = receipt_compares_actual_operation_and_binding_values(
            71, 71,
            "sha256:1111111111111111111111111111111111111111111111111111111111111111",
            "sha256:1111111111111111111111111111111111111111111111111111111111111112",
        );
        proof { assert(!matched); assert(matched); }
    }

    #[cfg(cockpit_verus_negative_invalid_external_evidence)]
    fn matching_operation_and_binding_cannot_return_malformed_evidence_digest() {
        let binding = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
        let observed = IndependentGitEffectReceipt {
            operation: 71, binding, verified_evidence: "sha256:invalid",
        };
        let evidence = exact_observed_receipt_returns_only_matching_canonical_evidence(
            71, binding, Some(&observed),
        );
        proof {
            reveal_strlit("sha256:invalid");
            assert(observed.verified_evidence@.len() == 14);
            assert(!canonical_sha256_text(observed.verified_evidence@));
            assert(evidence.is_none());
            assert(evidence.is_some());
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn mismatched_binding_cannot_authorize_external_receipt() {
        let matched = receipt_requires_operation_and_exact_binding(true, false);
        proof { assert(matched); }
    }
}

fn main() {}
