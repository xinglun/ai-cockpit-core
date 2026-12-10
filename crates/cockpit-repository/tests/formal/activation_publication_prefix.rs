use vstd::prelude::*;

#[path = "../../src/contract_amendment/activation_publication_rule.rs"]
mod rule;

use rule::{activation_reentry_window_open, next_activation_publication_step};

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
