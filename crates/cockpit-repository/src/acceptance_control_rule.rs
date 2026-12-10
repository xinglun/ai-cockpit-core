pub(super) enum AcceptanceReference {
    Unknown,
    Duplicate,
    Current,
}

macro_rules! acceptance_reference_route {
    ($declared:expr, $first_reference:expr) => {
        if !$declared {
            AcceptanceReference::Unknown
        } else if !$first_reference {
            AcceptanceReference::Duplicate
        } else {
            AcceptanceReference::Current
        }
    };
}

pub(super) use acceptance_reference_route;
