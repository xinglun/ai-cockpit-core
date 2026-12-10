macro_rules! outcome_receipt_route {
    ($return_only:expr, $supplied_progress:expr) => {
        if $return_only {
            (OutcomeReceiptRoute::ReturnOnly, None)
        } else {
            (OutcomeReceiptRoute::ManagedExternal, $supplied_progress)
        }
    };
}

pub(super) use outcome_receipt_route;
