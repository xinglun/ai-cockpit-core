macro_rules! ordinary_receipt_core_exact {
    ($exact:expr, $received:expr, $eq:expr) => {
        ($eq)(&$exact.results, &$received.results)
            && ($eq)(&$exact.execution_records, &$received.execution_records)
            && ($eq)(&$exact.receipt_candidates, &$received.receipt_candidates)
            && ($eq)(&$exact.nodes_planned, &$received.nodes_planned)
            && ($eq)(&$exact.nodes_executed, &$received.nodes_executed)
            && ($eq)(&$exact.nodes_reused, &$received.nodes_reused)
            && ($eq)(&$exact.rerun_stale, &$received.rerun_stale)
            && ($eq)(&$exact.rerun_unknown, &$received.rerun_unknown)
            && ($eq)(
                &$exact.protected_nodes_executed,
                &$received.protected_nodes_executed,
            )
            && ($eq)(
                &$exact.protected_nodes_skipped,
                &$received.protected_nodes_skipped,
            )
            && ($eq)(&$exact.processes_spawned, &$received.processes_spawned)
            && ($eq)(
                &$exact.process_spawn_failures,
                &$received.process_spawn_failures,
            )
            && ($eq)(&$exact.timeout_seconds, &$received.timeout_seconds)
            && ($eq)(&$exact.passed, &$received.passed)
    };
}

pub(super) use ordinary_receipt_core_exact;
