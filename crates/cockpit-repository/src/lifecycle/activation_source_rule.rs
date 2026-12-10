pub(super) enum ActivationSourceRoute {
    Keep,
    SetInitial,
    Refuse,
}

macro_rules! activation_source_route {
    ($has_incoming:expr, $exact_sequence:expr, $recorded_empty_array:expr) => {
        if !$has_incoming || $exact_sequence {
            ActivationSourceRoute::Keep
        } else if $recorded_empty_array {
            ActivationSourceRoute::SetInitial
        } else {
            ActivationSourceRoute::Refuse
        }
    };
}

pub(super) use activation_source_route;
