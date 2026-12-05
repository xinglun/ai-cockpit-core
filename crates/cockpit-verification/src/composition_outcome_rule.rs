macro_rules! composition_execution_outcome {
    ($unresolved:expr, $passed:expr, $has_failure:expr) => {
        if $unresolved {
            CompositionExecutionOutcome::Unknown
        } else if $passed {
            CompositionExecutionOutcome::Passed
        } else if $has_failure {
            CompositionExecutionOutcome::Failed
        } else {
            CompositionExecutionOutcome::Unknown
        }
    };
}

pub(super) use composition_execution_outcome;
