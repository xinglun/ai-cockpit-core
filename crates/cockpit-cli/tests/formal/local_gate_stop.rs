use vstd::prelude::*;

#[path = "../../src/local_repository_gates/gate_stop_rule.rs"]
mod rule;

use rule::{
    cleanup_code_scan, cleanup_summary_unconfirmed, development_gate_stop_unconfirmed,
    gate_reap_poll, gate_reap_wait_budget, native_gate_clean_record_matches, native_gate_stop_unconfirmed,
};

macro_rules! exact_spec_eq {
    ($left:expr, $right:expr) => { spec_eq($left, $right) };
}

verus! {
    enum ExitObservation {
        Code(i32),
        WithoutCode,
    }

    struct NativeStopRecord {
        schema: Option<u64>,
        gate: Option<Seq<u8>>,
        spawned: Option<bool>,
        capture_complete: Option<bool>,
        cleanup_uncertain: Option<bool>,
    }

    ghost enum StopEvidence {
        Native {
            status: Option<ExitObservation>,
            record: Option<NativeStopRecord>,
            expected_gate: Seq<u8>,
        },
        Development {
            direct_status: Option<i32>,
            report_state: Option<Seq<u8>>,
            summary: Option<(Option<Seq<u8>>, Seq<Option<Seq<u8>>>)>,
        },
    }

    spec fn cleanup_unknown_code() -> Seq<u8> {
        seq![b'g',b'a',b't',b'e',b'_',b'c',b'l',b'e',b'a',b'n',b'u',b'p',b'_',b'u',b'n',b'c',b'o',b'n',b'f',b'i',b'r',b'm',b'e',b'd']
    }

    spec fn publication_unknown_code() -> Seq<u8> {
        seq![b'r',b'e',b'p',b'o',b'r',b't',b'_',b'p',b'u',b'b',b'l',b'i',b'c',b'a',b't',b'i',b'o',b'n',b'_',b'u',b'n',b'c',b'o',b'n',b'f',b'i',b'r',b'm',b'e',b'd']
    }

    spec fn interruption_code() -> Seq<u8> {
        seq![b'g',b'a',b't',b'e',b'_',b'i',b'n',b't',b'e',b'r',b'r',b'u',b'p',b't',b'e',b'd']
    }

    spec fn interrupted_state() -> Seq<u8> {
        seq![b'i',b'n',b't',b'e',b'r',b'r',b'u',b'p',b't',b'e',b'd']
    }

    spec fn has_code(codes: Seq<Option<Seq<u8>>>, target: Seq<u8>) -> bool {
        exists|i: int| 0 <= i < codes.len() && #[trigger] codes[i] == Some(target)
    }

    spec fn cleanup_code_facts(codes: Seq<Option<Seq<u8>>>) -> (bool, bool) {
        (has_code(codes, cleanup_unknown_code()) || has_code(codes, publication_unknown_code()),
            has_code(codes, interruption_code()))
    }

    proof fn has_code_push(codes: Seq<Option<Seq<u8>>>, next: Option<Seq<u8>>, target: Seq<u8>)
        ensures
            has_code(codes.push(next), target) <==> has_code(codes, target) || next == Some(target),
    {
        if has_code(codes, target) {
            let i = choose|i: int| 0 <= i < codes.len() && #[trigger] codes[i] == Some(target);
            assert(codes.push(next)[i] == codes[i]);
        } else if next == Some(target) {
            assert(codes.push(next)[codes.len() as int] == next);
        }
        if has_code(codes.push(next), target) {
            let i = choose|i: int| 0 <= i < codes.push(next).len() && #[trigger] codes.push(next)[i] == Some(target);
            if i < codes.len() {
                assert(codes.push(next)[i] == codes[i]);
            } else {
                assert(i == codes.len());
                assert(codes.push(next)[i] == next);
            }
        }
    }

    proof fn cleanup_scan_matches_exact_failure_code_prefix(
        codes: Seq<Option<Seq<u8>>>, next: Option<Seq<u8>>,
    )
        ensures
            cleanup_code_facts(Seq::empty()) == (false, false),
            cleanup_code_scan!(
                exact_spec_eq, cleanup_code_facts(codes), next, cleanup_unknown_code(),
                publication_unknown_code(), interruption_code()
            ) == cleanup_code_facts(codes.push(next)),
    {
        has_code_push(codes, next, cleanup_unknown_code());
        has_code_push(codes, next, publication_unknown_code());
        has_code_push(codes, next, interruption_code());
    }

    proof fn clean_exit_requires_reap_and_bound_clean_record(evidence: StopEvidence) -> (unknown: bool)
        ensures unknown <==> match evidence {
            StopEvidence::Native { status, record, expected_gate } =>
                status.is_none() || !(match record {
                    Some(native) => native.schema == Some(1) && native.gate == Some(expected_gate)
                        && native.spawned == Some(true) && native.capture_complete == Some(true)
                        && native.cleanup_uncertain == Some(false),
                    None => false,
                }),
            StopEvidence::Development { direct_status, report_state, summary } =>
                direct_status != Some(130) || report_state != Some(interrupted_state())
                    || match summary {
                        None => true,
                        Some((publication, codes)) => publication.is_some()
                            || has_code(codes, cleanup_unknown_code())
                            || has_code(codes, publication_unknown_code())
                            || !has_code(codes, interruption_code()),
                    },
        },
    {
        match evidence {
            StopEvidence::Native { status, record, expected_gate } =>
                native_gate_stop_unconfirmed!(exact_spec_eq, status, record, expected_gate),
            StopEvidence::Development { direct_status, report_state, summary } => {
                let observed = match summary {
                    Some((publication, codes)) => Some((publication, cleanup_code_facts(codes))),
                    None => None,
                };
                development_gate_stop_unconfirmed!(
                    exact_spec_eq, direct_status, report_state, interrupted_state(), observed
                )
            },
        }
    }

    enum ReapError { Interrupted, Other }
    enum GateReapPoll { Reaped(ExitObservation), Pending, Failed(ReapError) }

    fn reap_interrupted(error: &ReapError) -> (interrupted: bool)
        ensures interrupted <==> matches!(error, ReapError::Interrupted),
    { matches!(error, ReapError::Interrupted) }

    fn reap_poll_preserves_reaped_pending_and_failed(observation: Result<Option<ExitObservation>, ReapError>)
        -> (result: GateReapPoll)
        ensures
            (result is Pending) <==> observation == Ok(None) || observation == Err(ReapError::Interrupted),
            match observation { Ok(Some(status)) => result == GateReapPoll::Reaped(status), _ => !(result is Reaped) },
            (result is Failed) <==> observation == Err(ReapError::Other),
    { gate_reap_poll!(observation, reap_interrupted) }

    fn final_reap_wait_is_capped_by_remaining_deadline(remaining: u64) -> (delay: Option<u64>)
        ensures
            delay.is_none() <==> remaining == 0,
            remaining > 0 ==> delay == Some(if remaining < 20_000_000 { remaining } else { 20_000_000 }),
    { gate_reap_wait_budget!(remaining, 0u64, 20_000_000u64) }

    #[cfg(cockpit_verus_negative)]
    proof fn wrapper_exit_without_a_bound_record_cannot_authorize_replay() {
        let unknown = clean_exit_requires_reap_and_bound_clean_record(
            StopEvidence::Native { status: Some(ExitObservation::Code(0)), record: None, expected_gate: seq![b'g',b'a',b't',b'e'] },
        );
        assert(!unknown);
    }
}

fn main() {}
