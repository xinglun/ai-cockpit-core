#[path = "../../src/verification_use_case/declared_verification_binding_rule.rs"]
mod rule;
use rule::{declared_inventory_admitted, frozen_caller_exact, frozen_context_exact, frozen_contract_exact, frozen_node_matches, frozen_request_exact, frozen_runtime_exact};
use vstd::prelude::*;

macro_rules! proof_equal { ($a:expr, $b:expr) => { exact_value($a, $b) }; }

verus! {
    spec fn exact_value<T>(a: T, b: T) -> bool { a == b }
    ghost struct RequestIdentity {
        work_item_id: Option<Seq<u8>>,
        node_id: Seq<u8>,
        program: Seq<u8>,
        args: Seq<Seq<u8>>,
        scope: Seq<Seq<u8>>,
        stage: Seq<u8>,
        runner: Seq<u8>,
        runtime_digest: Seq<u8>,
        base_commit: Option<Seq<u8>>,
        workers: usize,
        timeout_seconds: Option<u64>,
        policy: nat,
    }

    ghost struct RuntimeIdentity {
        runtime_version: Seq<u8>,
        protocol_version: u32,
        runtime_digest: Seq<u8>,
    }

    ghost struct CallerIdentity {
        schema_version: u32,
        actor: Seq<u8>,
        authority_source: Seq<u8>,
        assurance: nat,
    }

    enum Purpose {
        PlanOnly,
        Execute,
    }

    ghost struct PermitObservation {
        expected_request: Option<RequestIdentity>,
        observed_request: RequestIdentity,
        bound_work_item: Seq<u8>,
        purpose: Purpose,
        expected_runtime: RuntimeIdentity,
        observed_runtime: RuntimeIdentity,
        expected_caller: Option<CallerIdentity>,
        observed_caller: Option<CallerIdentity>,
        expected_contract: Seq<u8>,
        observed_contract: Seq<u8>,
        expected_raw_contract: Seq<u8>,
        observed_raw_contract: Seq<u8>,
    }

    spec fn admitted(o: PermitObservation) -> bool {
        frozen_node_matches!(proof_equal, o.expected_request, o.observed_request, o.observed_request.work_item_id, o.bound_work_item)
            && frozen_context_exact!(proof_equal, o.purpose, Purpose::Execute, o.expected_runtime, o.observed_runtime, o.expected_caller, o.observed_caller)
            && frozen_contract_exact!(proof_equal, o.expected_contract, o.observed_contract, o.expected_raw_contract, o.observed_raw_contract)
    }

    proof fn exact_declared_execution_binding(o: PermitObservation)
        ensures admitted(o) == (
            o.expected_request == Some(o.observed_request)
                && o.observed_request.work_item_id == Some(o.bound_work_item)
                && o.purpose == Purpose::Execute
                && o.expected_runtime == o.observed_runtime
                && o.expected_caller == o.observed_caller
                && o.expected_contract == o.observed_contract
                && o.expected_raw_contract == o.observed_raw_contract
        )
    {}

    spec fn example_request() -> RequestIdentity {
        RequestIdentity {
            work_item_id: Some(seq![1u8]),
            node_id: seq![2u8],
            program: seq![3u8],
            args: seq![seq![4u8], seq![5u8]],
            scope: seq![seq![6u8]],
            stage: seq![7u8],
            runner: seq![8u8],
            runtime_digest: seq![9u8],
            base_commit: Some(seq![10u8]),
            workers: 1,
            timeout_seconds: Some(30u64),
            policy: 0nat,
        }
    }

    spec fn example_runtime() -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_version: seq![11u8],
            protocol_version: 5,
            runtime_digest: seq![9u8],
        }
    }

    spec fn example_caller() -> CallerIdentity {
        CallerIdentity {
            schema_version: 1,
            actor: seq![12u8],
            authority_source: seq![13u8],
            assurance: 0nat,
        }
    }

    spec fn valid_observation() -> PermitObservation {
        PermitObservation {
            expected_request: Some(example_request()),
            observed_request: example_request(),
            bound_work_item: seq![1u8],
            purpose: Purpose::Execute,
            expected_runtime: example_runtime(),
            observed_runtime: example_runtime(),
            expected_caller: Some(example_caller()),
            observed_caller: Some(example_caller()),
            expected_contract: seq![14u8],
            observed_contract: seq![14u8],
            expected_raw_contract: seq![15u8],
            observed_raw_contract: seq![15u8],
        }
    }

    proof fn exact_original_binding_is_admitted() {
        assert(admitted(valid_observation()));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn another_work_item_cannot_borrow_permit() {
        let a = valid_observation();
        let r = RequestIdentity { work_item_id: Some(seq![99u8]), ..example_request() };
        let b = PermitObservation { observed_request: r, ..a };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_node)]
    proof fn another_node_cannot_borrow_permit() {
        let r = RequestIdentity { node_id: seq![99u8], ..example_request() };
        let b = PermitObservation { observed_request: r, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_program)]
    proof fn substituted_program_cannot_borrow_permit() {
        let r = RequestIdentity { program: seq![99u8], ..example_request() };
        let b = PermitObservation { observed_request: r, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_argv_order)]
    proof fn reordered_argv_cannot_borrow_permit() {
        let r = RequestIdentity { args: seq![seq![5u8], seq![4u8]], ..example_request() };
        let b = PermitObservation { observed_request: r, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_request_metadata)]
    proof fn different_timeout_cannot_borrow_permit() {
        let r = RequestIdentity { timeout_seconds: Some(31u64), ..example_request() };
        let b = PermitObservation { observed_request: r, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_runtime)]
    proof fn another_runtime_cannot_borrow_permit() {
        let r = RuntimeIdentity { protocol_version: 6, ..example_runtime() };
        let b = PermitObservation { observed_runtime: r, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_caller)]
    proof fn another_caller_cannot_borrow_permit() {
        let c = CallerIdentity { actor: seq![99u8], ..example_caller() };
        let b = PermitObservation { observed_caller: Some(c), ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_missing_caller)]
    proof fn missing_caller_cannot_borrow_present_permit() {
        let b = PermitObservation { observed_caller: None, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_plan_only)]
    proof fn plan_only_cannot_mint_execution_permit() {
        let b = PermitObservation { purpose: Purpose::PlanOnly, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_missing_node)]
    proof fn missing_node_cannot_borrow_permit() {
        let b = PermitObservation { expected_request: None, ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_contract)]
    proof fn changed_canonical_contract_cannot_borrow_permit() {
        let b = PermitObservation { observed_contract: seq![99u8], ..valid_observation() };
        assert(admitted(b));
    }

    #[cfg(cockpit_verus_negative_frozen_raw_contract)]
    proof fn changed_raw_contract_cannot_borrow_permit() {
        let b = PermitObservation { observed_raw_contract: seq![99u8], ..valid_observation() };
        assert(admitted(b));
    }

    spec fn inventory_admitted(declared: usize, requested: usize, unique: usize, all_match: bool) -> bool {
        declared_inventory_admitted!(declared, requested, unique, all_match)
    }

    proof fn exact_declared_inventory_admission(declared: usize, requested: usize, unique: usize, all_match: bool)
        ensures
            declared > 0 ==> inventory_admitted(declared, requested, unique, all_match)
                == (unique == declared && requested == declared && all_match),
            declared == 0 ==> inventory_admitted(declared, requested, unique, all_match)
                == (requested > 0),
            requested == 0 ==> !inventory_admitted(declared, requested, unique, all_match),
    {}

    #[cfg(cockpit_verus_negative_inventory_empty_request)]
    proof fn empty_request_set_is_admitted() {
        assert(inventory_admitted(0, 0, 0, true));
    }

    #[cfg(cockpit_verus_negative_inventory_partial)]
    proof fn partial_declared_inventory_is_admitted() {
        assert(inventory_admitted(2, 1, 2, true));
    }

    #[cfg(cockpit_verus_negative_inventory_duplicate)]
    proof fn duplicate_declared_nodes_are_admitted() {
        assert(inventory_admitted(2, 2, 1, true));
    }

    #[cfg(cockpit_verus_negative_inventory_mismatch)]
    proof fn substituted_declared_command_is_admitted() {
        assert(inventory_admitted(1, 1, 1, false));
    }
}
