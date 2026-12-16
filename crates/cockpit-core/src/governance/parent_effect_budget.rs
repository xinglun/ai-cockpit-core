mod rule;
use rule::parent_spend_decision;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParentSlotFact {
    InstalledHere,
    ExactExisting,
    OtherOperation,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParentSpendDecision {
    InvokeOnce,
    ObserveOnly,
    Exhausted,
    Unavailable,
    NotEnrolled,
}

pub const fn decide_parent_spend(admitted: bool, slot: ParentSlotFact) -> ParentSpendDecision {
    parent_spend_decision!(admitted, slot)
}
