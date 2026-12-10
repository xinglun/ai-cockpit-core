macro_rules! exact_archived_derivative {
    ($results_match:expr, $executions_match:expr, $reported_processes:expr, $native_processes:expr) => {
        match $reported_processes {
            Some(count) => ($results_match) && ($executions_match) && count == ($native_processes),
            None => false,
        }
    };
}

pub(super) use exact_archived_derivative;
