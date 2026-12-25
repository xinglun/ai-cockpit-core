use vstd::prelude::*;

#[path = "../../src/coordination_registration_route_rule.rs"]
mod rule;

use rule::{registration_reader_matches_requested_identity, registration_update_route};

verus! {
    ghost struct RuntimeObservation {
        schema_version: u32,
        runtime_version: Seq<u8>,
        runtime_digest: Seq<u8>,
        capability: Seq<u8>,
    }

    ghost struct EnvironmentObservation {
        schema_version: u32,
        environment_digest: Seq<u8>,
        observed_inputs: Seq<Seq<u8>>,
    }

    ghost enum OutcomeStageObservation {
        InterfaceStable,
        ComposableHead,
        MergedTarget,
    }

    ghost struct ProvidedOutcomeObservation {
        outcome_id: Seq<u8>,
        interface_contract: Seq<u8>,
        behavior_contract: Seq<u8>,
        published_head: Seq<u8>,
        stage: OutcomeStageObservation,
        evidence_refs: Seq<Seq<u8>>,
    }

    ghost struct ConsumedOutcomeObservation {
        provider_work_item_id: Seq<u8>,
        outcome_id: Seq<u8>,
        minimum_stage: OutcomeStageObservation,
        verification_required: bool,
    }

    ghost enum ResourceClaimModeObservation {
        Exclusive,
        Shared,
    }

    ghost struct ResourceClaimObservation {
        resource_id: Seq<u8>,
        mode: ResourceClaimModeObservation,
        serial: bool,
    }

    ghost struct IntegrationResponsibilityObservation {
        responsible_work_item_id: Seq<u8>,
        target_branch: Seq<u8>,
        composition_order: Seq<Seq<u8>>,
        rationale: Seq<u8>,
    }

    ghost struct CompositionVerificationObservation {
        compatibility_constraints: Seq<Seq<u8>>,
        required_scenarios: Seq<Seq<u8>>,
        reusable_nodes: Seq<Seq<u8>>,
    }

    ghost struct DeclarationObservation {
        provided_outcomes: Seq<ProvidedOutcomeObservation>,
        consumed_outcomes: Seq<ConsumedOutcomeObservation>,
        resource_claims: Seq<ResourceClaimObservation>,
        integration_responsibility: IntegrationResponsibilityObservation,
        composition_verification: CompositionVerificationObservation,
    }

    ghost struct RegistrationObservation {
        schema_version: u32,
        repository_id: Seq<u8>,
        work_item_id: Seq<u8>,
        contract_digest: Seq<u8>,
        worktree_path: Seq<u8>,
        branch: Seq<u8>,
        head: Seq<u8>,
        generation: u64,
        declaration: DeclarationObservation,
        runtime: RuntimeObservation,
        environment: Option<EnvironmentObservation>,
    }

    spec fn exact_registration_fields(stored: RegistrationObservation, requested: RegistrationObservation) -> bool {
        stored == requested
    }

    proof fn exact_replay_or_strictly_new_generation(
        stored: RegistrationObservation, requested: RegistrationObservation,
    ) -> (route: (bool, bool))
        ensures
            route.0 == (stored == requested),
            route.1 <==> stored != requested && requested.generation > stored.generation,
            !(route.0 && route.1),
    {
        registration_update_route!(stored => requested, left, right => exact_registration_fields(left, right))
    }

    proof fn typed_registration_requires_full_replay_or_new_generation(
        stored: RegistrationObservation, requested: RegistrationObservation,
    )
        ensures
            registration_update_route!(
                stored => requested, left, right => exact_registration_fields(left, right)
            ) == (
                stored.schema_version == requested.schema_version && stored.repository_id == requested.repository_id
                    && stored.work_item_id == requested.work_item_id && stored.contract_digest == requested.contract_digest
                    && stored.worktree_path == requested.worktree_path && stored.branch == requested.branch
                    && stored.head == requested.head && stored.generation == requested.generation
                    && stored.declaration.provided_outcomes == requested.declaration.provided_outcomes
                    && stored.declaration.consumed_outcomes == requested.declaration.consumed_outcomes
                    && stored.declaration.resource_claims == requested.declaration.resource_claims
                    && stored.declaration.integration_responsibility.responsible_work_item_id == requested.declaration.integration_responsibility.responsible_work_item_id
                    && stored.declaration.integration_responsibility.target_branch == requested.declaration.integration_responsibility.target_branch
                    && stored.declaration.integration_responsibility.composition_order == requested.declaration.integration_responsibility.composition_order
                    && stored.declaration.integration_responsibility.rationale == requested.declaration.integration_responsibility.rationale
                    && stored.declaration.composition_verification.compatibility_constraints == requested.declaration.composition_verification.compatibility_constraints
                    && stored.declaration.composition_verification.required_scenarios == requested.declaration.composition_verification.required_scenarios
                    && stored.declaration.composition_verification.reusable_nodes == requested.declaration.composition_verification.reusable_nodes
                    && stored.runtime.schema_version == requested.runtime.schema_version
                    && stored.runtime.runtime_version == requested.runtime.runtime_version
                    && stored.runtime.runtime_digest == requested.runtime.runtime_digest
                    && stored.runtime.capability == requested.runtime.capability
                    && exact_environment_observation(stored.environment, requested.environment),
                stored != requested && requested.generation > stored.generation
            ),
    {}

    spec fn exact_environment_observation(
        stored: Option<EnvironmentObservation>, requested: Option<EnvironmentObservation>,
    ) -> bool {
        match (stored, requested) {
            (None, None) => true,
            (Some(left), Some(right)) => left.schema_version == right.schema_version
                && left.environment_digest == right.environment_digest
                && left.observed_inputs == right.observed_inputs,
            _ => false,
        }
    }

    spec fn work_item_equal(stored: Seq<u8>, requested: Seq<u8>) -> bool {
        stored == requested
    }

    proof fn requested_registration_reader_requires_exact_stored_identity(
        stored_work_item: Seq<u8>, requested_work_item: Seq<u8>,
    )
        ensures
            registration_reader_matches_requested_identity!(stored_work_item => requested_work_item, work_item_equal)
                <==> stored_work_item == requested_work_item,
    {}

    spec fn specimen(branch: Seq<u8>) -> RegistrationObservation {
        RegistrationObservation {
            schema_version: 1, repository_id: seq![1u8], work_item_id: seq![2u8],
            contract_digest: seq![3u8], worktree_path: seq![4u8], branch, head: seq![5u8],
            generation: 2,
            declaration: DeclarationObservation {
                provided_outcomes: Seq::empty(),
                consumed_outcomes: Seq::empty(),
                resource_claims: Seq::empty(),
                integration_responsibility: IntegrationResponsibilityObservation {
                    responsible_work_item_id: seq![2u8],
                    target_branch: seq![9u8, 1u8],
                    composition_order: seq![seq![2u8]],
                    rationale: seq![10u8],
                },
                composition_verification: CompositionVerificationObservation {
                    compatibility_constraints: Seq::empty(),
                    required_scenarios: Seq::empty(),
                    reusable_nodes: Seq::empty(),
                },
            },
            runtime: RuntimeObservation { schema_version: 1, runtime_version: seq![6u8],
                runtime_digest: seq![7u8], capability: seq![8u8] },
            environment: None,
        }
    }

    #[cfg(cockpit_verus_negative_registration_reader_identity)]
    proof fn substituted_stored_registration_cannot_bind_requested_work_item() {
        let admitted = registration_reader_matches_requested_identity!(seq![2u8] => seq![1u8], work_item_equal);
        assert(admitted);
    }

    #[cfg(cockpit_verus_negative_registration_nested_declaration)]
    proof fn changed_nested_target_cannot_replay_same_generation() {
        let stored = specimen(seq![1u8]);
        let requested = RegistrationObservation {
            declaration: DeclarationObservation {
                integration_responsibility: IntegrationResponsibilityObservation {
                    target_branch: seq![9u8, 2u8],
                    ..stored.declaration.integration_responsibility
                },
                ..stored.declaration
            },
            ..stored
        };
        assert(stored.declaration.integration_responsibility.target_branch[1] == 1u8);
        assert(requested.declaration.integration_responsibility.target_branch[1] == 2u8);
        assert(stored != requested);
        let route = exact_replay_or_strictly_new_generation(stored, requested);
        assert(route.0 || route.1);
    }

    #[cfg(cockpit_verus_negative_registration_environment_observation)]
    proof fn changed_environment_inputs_cannot_replay_same_generation() {
        let stored = RegistrationObservation {
            environment: Some(EnvironmentObservation {
                schema_version: 1,
                environment_digest: seq![11u8],
                observed_inputs: seq![seq![12u8, 1u8]],
            }),
            ..specimen(seq![1u8])
        };
        let requested = RegistrationObservation {
            environment: Some(EnvironmentObservation {
                schema_version: 1,
                environment_digest: seq![11u8],
                observed_inputs: seq![seq![12u8, 2u8]],
            }),
            ..stored
        };
        assert(stored.environment.unwrap().observed_inputs[0][1] == 1u8);
        assert(requested.environment.unwrap().observed_inputs[0][1] == 2u8);
        assert(stored != requested);
        let route = exact_replay_or_strictly_new_generation(stored, requested);
        assert(route.0 || route.1);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn different_registration_cannot_replace_same_generation() {
        let route = exact_replay_or_strictly_new_generation(specimen(seq![1u8]), specimen(seq![2u8]));
        assert(route.1);
    }
}

fn main() {}
