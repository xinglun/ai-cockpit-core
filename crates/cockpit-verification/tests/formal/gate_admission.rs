use vstd::prelude::*;

#[path = "../../src/gate_admission/rule.rs"]
mod rule;
use rule::{
    Answer, Assessment, InputEvidence, Territory, change_reconciled, gate_removal_admitted, is_no,
    legacy_gate_kept, new_gate_admitted, scope_correction_kept,
};

verus! {
    #[verifier::external_type_specification]
    pub struct ExAnswer(rule::Answer);

    #[verifier::external_type_specification]
    pub struct ExTerritory(rule::Territory);

    #[verifier::external_type_specification]
    pub struct ExInputEvidence(rule::InputEvidence);

    #[verifier::external_type_specification]
    pub struct ExAssessment(rule::Assessment);

    fn admitted(
        assessment: Assessment,
        territory: Territory,
        evidence: InputEvidence,
        unique: bool,
        accepted: bool,
    ) -> (allowed: bool)
        ensures
            allowed ==> assessment.pure_rule == Answer::No && assessment.call_route == Answer::No
                && assessment.already_proven == Answer::No && assessment.neither == Answer::No,
            allowed ==> unique && accepted,
            allowed ==> match territory {
                Territory::PhysicalWitness => assessment.physical_fact == Answer::Yes
                    && assessment.trusted_structure == Answer::No
                    && evidence == InputEvidence::ObservedPhysicalEnvironment,
                Territory::TcbStructure => assessment.trusted_structure == Answer::Yes
                    && assessment.physical_fact == Answer::No
                    && evidence == InputEvidence::ObservedTcbSourceStructure,
            },
            evidence == InputEvidence::ConstructedDomainState
                || evidence == InputEvidence::CallRouteType ==> !allowed,
            assessment.pure_rule == Answer::No && assessment.call_route == Answer::No
                && assessment.already_proven == Answer::No && assessment.neither == Answer::No
                && assessment.physical_fact == Answer::Yes
                && assessment.trusted_structure == Answer::No
                && territory == Territory::PhysicalWitness
                && evidence == InputEvidence::ObservedPhysicalEnvironment && unique && accepted
                ==> allowed,
            assessment.pure_rule == Answer::No && assessment.call_route == Answer::No
                && assessment.already_proven == Answer::No && assessment.neither == Answer::No
                && assessment.physical_fact == Answer::No
                && assessment.trusted_structure == Answer::Yes
                && territory == Territory::TcbStructure
                && evidence == InputEvidence::ObservedTcbSourceStructure && unique && accepted
                ==> allowed,
    {
        new_gate_admitted!(assessment, territory, evidence, unique, accepted)
    }

    fn kept(frozen_identity: bool, releasing: bool, replaced: bool) -> (result: bool)
        ensures
            result <==> frozen_identity && !releasing && !replaced,
    {
        legacy_gate_kept!(frozen_identity, releasing, replaced)
    }

    fn removed(replacement_accepted: bool, requirement_withdrawn: bool) -> (result: bool)
        ensures
            result <==> replacement_accepted || requirement_withdrawn,
    {
        gate_removal_admitted!(replacement_accepted, requirement_withdrawn)
    }

    fn reconciled(named: bool, accepted: bool, obliged: bool, pure_rule: bool, proven: bool) -> (result: bool)
        ensures
            result <==> named && accepted && obliged && (pure_rule ==> proven),
    {
        change_reconciled!(named, accepted, obliged, pure_rule, proven)
    }

    fn corrected(only_inputs: bool, dropped_are_gone: bool, accepted: bool) -> (result: bool)
        ensures
            result <==> only_inputs && dropped_are_gone && accepted,
    {
        scope_correction_kept!(only_inputs, dropped_are_gone, accepted)
    }

    fn physical() -> (assessment: Assessment)
        ensures
            assessment.pure_rule == Answer::No && assessment.call_route == Answer::No
                && assessment.already_proven == Answer::No && assessment.neither == Answer::No
                && assessment.physical_fact == Answer::Yes
                && assessment.trusted_structure == Answer::No,
    {
        Assessment {
            pure_rule: Answer::No,
            call_route: Answer::No,
            already_proven: Answer::No,
            physical_fact: Answer::Yes,
            trusted_structure: Answer::No,
            neither: Answer::No,
        }
    }

    fn only_an_accepted_unique_witness_of_a_real_fact_is_admitted() {
        let accepted = admitted(physical(), Territory::PhysicalWitness,
            InputEvidence::ObservedPhysicalEnvironment, true, true);
        let kept_until_replaced = kept(true, false, false);
        let unreplaced = removed(false, false);
        proof {
            assert(accepted);
            assert(kept_until_replaced);
            assert(!unreplaced);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_constructed_input_cannot_justify_a_gate() {
        let allowed = admitted(physical(), Territory::PhysicalWitness,
            InputEvidence::ConstructedDomainState, true, true);
        proof {
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative_gate_admission_self_accepted)]
    fn a_gate_without_independent_acceptance_is_refused() {
        let allowed = admitted(physical(), Territory::PhysicalWitness,
            InputEvidence::ObservedPhysicalEnvironment, true, false);
        proof {
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative_gate_admission_unreplaced)]
    fn a_gate_cannot_be_removed_without_a_replacement() {
        let allowed = removed(false, false);
        proof {
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative_gate_admission_unproven_rule)]
    fn an_unproven_pure_rule_is_refused() {
        let result = reconciled(true, true, true, true, false);
        proof {
            assert(result);
        }
    }

    #[cfg(cockpit_verus_negative_gate_admission_unplanned)]
    fn an_unnamed_change_is_refused() {
        let result = reconciled(false, true, true, false, false);
        proof {
            assert(result);
        }
    }
}

fn main() {}
