pub(super) enum ActivationSourceRoute {
    Keep,
    SetInitial,
    Refuse,
}

macro_rules! activation_source_route {
    ($incoming:expr, $recorded:expr) => {
        activation_source_route!(
            $incoming,
            $recorded,
            |left, right| left == right,
            |sequence: &Vec<_>| sequence.is_empty()
        )
    };
    ($incoming:expr, $recorded:expr, $sequence_equal:expr, $sequence_empty:expr) => {{
        let (exact_sequence, recorded_empty_array) = match $recorded {
            Some(recorded) => (
                ($sequence_equal)(recorded, $incoming),
                ($sequence_empty)(recorded),
            ),
            None => (false, false),
        };
        activation_source_route!(
            !($sequence_empty)($incoming),
            exact_sequence,
            recorded_empty_array
        )
    }};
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
