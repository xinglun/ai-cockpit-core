use vstd::prelude::*;

#[allow(dead_code, unused_imports)]
#[path = "../../src/verification_restart_rule.rs"]
mod rule;

use rule::{
    ExactNodeRestart, PriorRestartBinding, RestartCustody, RestartTerminal, exact_node_restart_allowed,
    exact_prior_restart_binding, owned_timeout_wait_is_bound,
};

verus! {
    #[verifier::external_type_specification]
    struct ExRestartTerminal(RestartTerminal);

    #[verifier::external_type_specification]
    struct ExRestartCustody(RestartCustody);

    #[verifier::external_type_specification]
    struct ExExactNodeRestart(ExactNodeRestart);

    enum CommandResult {
        Succeeded,
        Failed,
        Unknown,
    }

    struct TimeoutObservation<T> {
        unmanaged_descendants_unproved: bool,
        timed_out: bool,
        spawned: bool,
        passed: bool,
        command_result: Option<CommandResult>,
        exit_code: Option<i32>,
        termination_signal: Option<i32>,
        cleanup_uncertainty: Option<T>,
    }

    fn may_admit_exact_node(observation: ExactNodeRestart) -> (allowed: bool)
        ensures
            allowed <==> match observation {
                ExactNodeRestart::NoEstablishedDispatch => true,
                ExactNodeRestart::Established { terminal, custody } =>
                    terminal is Bound && custody is Released,
            },
            observation is NoEstablishedDispatch ==> allowed,
            forall|custody: RestartCustody| observation ==
                (ExactNodeRestart::Established { terminal: RestartTerminal::Unconfirmed, custody }) ==> !allowed,
            forall|terminal: RestartTerminal| observation ==
                (ExactNodeRestart::Established { terminal, custody: RestartCustody::Unconfirmed }) ==> !allowed,
    {
        exact_node_restart_allowed!(observation)
    }

    fn may_bind_timeout_wait<T>(linux: bool, record: &TimeoutObservation<T>) -> (bound: bool)
        ensures
            bound <==> linux && !record.unmanaged_descendants_unproved && record.timed_out
                && record.spawned && !record.passed
                && (record.command_result.is_none() || record.command_result == Some(CommandResult::Failed))
                && record.exit_code.is_none()
                && record.termination_signal.is_some() && record.termination_signal.unwrap() > 0
                && record.cleanup_uncertainty.is_none(),
            record.termination_signal.is_none() || record.cleanup_uncertainty.is_some()
                || !linux || record.unmanaged_descendants_unproved ==> !bound,
    {
        owned_timeout_wait_is_bound!(linux, record, CommandResult::Failed)
    }

    #[verifier::external_type_specification]
    struct ExPriorRestartBinding<D, S, C>(PriorRestartBinding<D, S, C>);

    spec fn exact_binding_value<T>(left: &T, right: &T) -> bool {
        *left == *right
    }

    spec fn same_prior_binding<C>(
        left: &PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>,
        right: &PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>,
    ) -> bool {
        left.repository_id == right.repository_id
            && left.work_item_id == right.work_item_id
            && left.runtime_version == right.runtime_version
            && left.runtime_digest == right.runtime_digest
            && left.contract_digest == right.contract_digest
            && left.contract_execution_scope_digest == right.contract_execution_scope_digest
            && left.repository_snapshot_digest == right.repository_snapshot_digest
            && left.commands == right.commands
    }

    proof fn prior_terminal_requires_exact_preparation_and_optional_dispatch<C>(
        prepared: &PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>,
        completed: &PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>,
        dispatch: Option<&PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>>,
    ) -> (admitted: bool)
        ensures
            admitted == (same_prior_binding(prepared, completed)
                && match dispatch {
                    Some(claim) => same_prior_binding(prepared, claim),
                    None => true,
                }),
    {
        exact_prior_restart_binding!(prepared, completed, dispatch, exact_binding_value)
    }

    #[cfg(cockpit_verus_negative_prior_binding)]
    proof fn substituted_prior_runtime_or_commands_cannot_release<C>(
        prepared: &PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>,
        completion: &PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>,
        dispatch: &PriorRestartBinding<Seq<u8>, Seq<u8>, Seq<C>>,
    ) {
        if prepared.runtime_digest != dispatch.runtime_digest || prepared.commands != completion.commands {
            let admitted = prior_terminal_requires_exact_preparation_and_optional_dispatch(
                prepared, completion, Some(dispatch),
            );
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative_timeout_cleanup)]
    fn timeout_with_unknown_cleanup_can_bind() {
        let record = TimeoutObservation {
            unmanaged_descendants_unproved: false,
            timed_out: true,
            spawned: true,
            passed: false,
            command_result: Some(CommandResult::Failed),
            exit_code: None,
            termination_signal: Some(9),
            cleanup_uncertainty: Some(()),
        };
        let bound = may_bind_timeout_wait(true, &record);
        proof { assert(bound); }
    }

    #[cfg(cockpit_verus_negative_timeout_wait)]
    fn timeout_without_native_wait_can_bind() {
        let record = TimeoutObservation::<()> {
            unmanaged_descendants_unproved: false,
            timed_out: true,
            spawned: true,
            passed: false,
            command_result: Some(CommandResult::Failed),
            exit_code: None,
            termination_signal: None,
            cleanup_uncertainty: None,
        };
        let bound = may_bind_timeout_wait(true, &record);
        proof { assert(bound); }
    }

    #[cfg(cockpit_verus_negative)]
    fn previously_dispatched_unknown_can_repeat() {
        let allowed = may_admit_exact_node(ExactNodeRestart::Established {
            terminal: RestartTerminal::Unconfirmed,
            custody: RestartCustody::Released,
        });
        proof {
            assert(allowed);
        }
    }
}

fn main() {}
