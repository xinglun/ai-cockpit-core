use vstd::prelude::*;

#[path = "../../src/dependency_audit/scan_retry_rule.rs"]
mod rule;
use rule::may_retry_complete_empty_scan;

verus! {
    enum ScanMode {
        Initial { checkout: Seq<u8>, digest: Seq<u8> },
        AuthorizedRetry,
    }
    spec fn empty_bytes(value: Seq<u8>) -> bool { value.len() == 0 }
    spec fn exact_bytes(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }

    proof fn retry_requires_complete_success_and_remaining_budget(
        mode: ScanMode,
        complete_probe_status: Option<i32>,
        stdout: Seq<u8>,
        stderr: Seq<u8>,
        observed_database_revision: Option<Seq<u8>>,
        bound_database_revision: Seq<u8>,
        observed_at: u64,
        deadline: u64,
    ) -> (retry: bool)
        ensures
            retry <==> mode is Initial && complete_probe_status == Some(0)
                && stdout.len() == 0 && stderr.len() == 0
                && observed_database_revision == Some(bound_database_revision)
                && observed_at < deadline,
    {
        may_retry_complete_empty_scan!(
            mode, complete_probe_status, stdout, stderr, observed_database_revision,
            bound_database_revision, observed_at, deadline, empty_bytes, exact_bytes
        )
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unknown_probe_cannot_retry() {
        let revision = Seq::<u8>::new(40, |i: int| 97u8);
        let retry = retry_requires_complete_success_and_remaining_budget(
            ScanMode::Initial { checkout: seq![47u8, 116u8, 109u8, 112u8], digest: Seq::<u8>::new(64, |i: int| 98u8) },
            None, Seq::<u8>::empty(), Seq::<u8>::empty(), Some(revision), revision, 3, 4
        );
        assert(retry);
    }
}

fn main() {}
