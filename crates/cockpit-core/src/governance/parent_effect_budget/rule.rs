macro_rules! parent_spend_decision {
    ($admitted:expr, $slot:expr) => {
        match ($admitted, $slot) {
            (false, _) => ParentSpendDecision::NotEnrolled,
            (true, ParentSlotFact::InstalledHere) => ParentSpendDecision::InvokeOnce,
            (true, ParentSlotFact::ExactExisting) => ParentSpendDecision::ObserveOnly,
            (true, ParentSlotFact::OtherOperation) => ParentSpendDecision::Exhausted,
            (true, ParentSlotFact::Unknown) => ParentSpendDecision::Unavailable,
        }
    };
}

pub(crate) use parent_spend_decision;
