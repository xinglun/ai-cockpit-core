macro_rules! outcome_receipt_role {
    ($host_return_only:expr) => {
        match $host_return_only {
            true => OutcomeReceiptRoute::ReturnOnly,
            false => OutcomeReceiptRoute::ManagedExternal,
        }
    };
}

macro_rules! outcome_receipt_route {
    ($role:expr, $supplied_progress:expr) => {
        match $role {
            OutcomeReceiptRoute::ReturnOnly => (OutcomeReceiptRoute::ReturnOnly, None),
            OutcomeReceiptRoute::ManagedExternal => {
                (OutcomeReceiptRoute::ManagedExternal, $supplied_progress)
            }
        }
    };
}

pub(super) use {outcome_receipt_role, outcome_receipt_route};
