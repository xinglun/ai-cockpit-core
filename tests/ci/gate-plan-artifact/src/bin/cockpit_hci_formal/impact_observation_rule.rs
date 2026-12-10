macro_rules! observed_impact_or_failure {
    ($capture_failure:expr, $exact_facts:expr) => {
        match ($capture_failure, $exact_facts) {
            (Some(error), _) => Err(error),
            (None, exact_facts) => Ok(exact_facts),
        }
    };
}

pub(super) use observed_impact_or_failure;
