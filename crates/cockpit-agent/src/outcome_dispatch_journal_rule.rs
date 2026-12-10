macro_rules! outcome_dispatch_step {
    ($complete:expr, $pending:expr, $start_allowed:expr) => {
        if $complete {
            DispatchStep::Complete
        } else if $pending || !$start_allowed {
            DispatchStep::ObservePending
        } else {
            DispatchStep::StartNext
        }
    };
}

pub(super) use outcome_dispatch_step;
