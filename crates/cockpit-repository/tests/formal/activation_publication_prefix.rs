use vstd::prelude::*;

#[path = "../../src/contract_amendment/activation_publication_rule.rs"]
mod rule;

use rule::{
    activation_reentry_window_open, classify_activation_bytes, next_activation_publication_step,
};

verus! {
    enum ActivationSide {
        Before,
        After,
        Other,
    }

    enum ActivationPublication {
        Mirror,
        Contract,
        Summary,
        Marker,
    }

    fn select_next_write(
        source_validated: bool,
        marker_present: bool,
        mirror_present: bool,
        contract: ActivationSide,
        summary: ActivationSide,
    ) -> (step: Option<ActivationPublication>)
        ensures
            (step == Some(ActivationPublication::Mirror)) <==>
                source_validated && !marker_present && !mirror_present && contract is Before && summary is Before,
            (step == Some(ActivationPublication::Contract)) <==>
                source_validated && !marker_present && mirror_present && contract is Before && summary is Before,
            (step == Some(ActivationPublication::Summary)) <==>
                source_validated && !marker_present && mirror_present && contract is After && summary is Before,
            (step == Some(ActivationPublication::Marker)) <==>
                source_validated && !marker_present && mirror_present && contract is After && summary is After,
            !source_validated || marker_present || contract is Other || summary is Other
                || (contract is Before && summary is After)
                || (!mirror_present && (contract is After || summary is After))
                ==> step.is_none(),
    {
        if activation_reentry_window_open!(source_validated, marker_present) {
            next_activation_publication_step!(mirror_present, contract, summary)
        } else {
            None
        }
    }

    spec fn equal_bytes(left: Seq<u8>, right: Seq<u8>) -> bool {
        left =~= right
    }

    proof fn activation_classifies_exact_bytes_with_before_precedence(
        current: Seq<u8>, before: Seq<u8>, after: Seq<u8>,
    ) {
        let side = classify_activation_bytes!(current, before, after, equal_bytes);
        assert((side is Before) <==> (current =~= before));
        assert((side is After) <==> !(current =~= before) && (current =~= after));
        assert((side is Other) <==> !(current =~= before) && !(current =~= after));
    }

    proof fn durable_activation_prefix_advances_in_exact_order(
        contract_before: Seq<u8>, contract_after: Seq<u8>,
        summary_before: Seq<u8>, summary_after: Seq<u8>,
    )
        requires
            !(contract_before =~= contract_after),
            !(summary_before =~= summary_after),
    {
        let contract_old = classify_activation_bytes!(
            contract_before, contract_before, contract_after, equal_bytes
        );
        let contract_new = classify_activation_bytes!(
            contract_after, contract_before, contract_after, equal_bytes
        );
        let summary_old = classify_activation_bytes!(
            summary_before, summary_before, summary_after, equal_bytes
        );
        let summary_new = classify_activation_bytes!(
            summary_after, summary_before, summary_after, equal_bytes
        );
        assert(next_activation_publication_step!(false, contract_old, summary_old)
            == Some(ActivationPublication::Mirror));
        assert(next_activation_publication_step!(true, contract_old, summary_old)
            == Some(ActivationPublication::Contract));
        assert(next_activation_publication_step!(true, contract_new, summary_old)
            == Some(ActivationPublication::Summary));
        assert(next_activation_publication_step!(true, contract_new, summary_new)
            == Some(ActivationPublication::Marker));
        assert(!activation_reentry_window_open!(true, true));
    }

    #[cfg(cockpit_verus_negative)]
    fn summary_written_before_contract_can_resume() {
        let step = select_next_write(
            true, false, true, ActivationSide::Before, ActivationSide::After,
        );
        proof {
            assert(step.is_some());
        }
    }
}

fn main() {}
