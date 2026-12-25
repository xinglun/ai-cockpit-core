#[path = "../../src/governance/protected_host_write/rule.rs"]
mod rule;
use rule::{protected_host_write_exact_inputs, protected_host_write_matches};
use vstd::prelude::*;

verus! {
fn a_current_protected_host_write_requires_all_exact_inputs(
    executor_canonical: bool, ordinary_canonical: bool,
    current: &str, executor: &str, ordinary: &str,
    endpoint_canonical: bool, expected_endpoint: &str, locked_endpoint: &str,
    expected_epoch: u64, locked_epoch: u64,
    snapshot_canonical: bool, expected_snapshot: &str, locked_snapshot: &str,
    previous_canonical: bool, expected_previous: Option<&str>, locked_previous: Option<&str>,
) -> (accepted: bool)
    ensures
        accepted <==> executor_canonical && ordinary_canonical && current@ == executor@ && executor@ != ordinary@
            && endpoint_canonical && expected_endpoint@ == locked_endpoint@
            && expected_epoch != 0 && expected_epoch == locked_epoch
            && snapshot_canonical && expected_snapshot@ == locked_snapshot@
            && previous_canonical && (match (expected_previous, locked_previous) {
                (Some(expected), Some(locked)) => expected@ == locked@,
                (None, None) => true,
                _ => false,
            }),
{
    protected_host_write_exact_inputs!(
        executor_canonical, ordinary_canonical, current, executor, ordinary,
        endpoint_canonical, expected_endpoint, locked_endpoint, expected_epoch, locked_epoch,
        snapshot_canonical, expected_snapshot, locked_snapshot,
        previous_canonical, expected_previous, locked_previous
    )
}

#[cfg(cockpit_verus_negative)]
fn current_executor_cannot_bypass_a_changed_old_rule() {
    let executor = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1";
    let ordinary = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2";
    let endpoint = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3";
    let snapshot = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4";
    let previous = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5";
    let changed = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa6";
    let accepted = a_current_protected_host_write_requires_all_exact_inputs(
        true, true, executor, executor, ordinary, true, endpoint, endpoint, 1, 1,
        true, snapshot, snapshot, true, Some(previous), Some(changed)
    );
    proof { assert(accepted); }
}
}

fn main() {}
