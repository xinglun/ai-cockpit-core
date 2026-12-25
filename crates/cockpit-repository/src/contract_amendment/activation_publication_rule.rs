macro_rules! activation_reentry_window_open {
    ($source_validated:expr, $marker_present:expr) => {
        ($source_validated) && !($marker_present)
    };
}

pub(super) use activation_reentry_window_open;

macro_rules! next_activation_publication_step {
    ($mirror_present:expr, $contract:expr, $summary:expr) => {
        match ($mirror_present, $contract, $summary) {
            (false, ActivationSide::Before, ActivationSide::Before) => {
                Some(ActivationPublication::Mirror)
            }
            (true, ActivationSide::Before, ActivationSide::Before) => {
                Some(ActivationPublication::Contract)
            }
            (true, ActivationSide::After, ActivationSide::Before) => {
                Some(ActivationPublication::Summary)
            }
            (true, ActivationSide::After, ActivationSide::After) => {
                Some(ActivationPublication::Marker)
            }
            _ => None,
        }
    };
}

pub(super) use next_activation_publication_step;

macro_rules! classify_activation_bytes {
    ($current:expr, $before:expr, $after:expr, $equal:expr) => {
        if ($equal)($current, $before) {
            ActivationSide::Before
        } else if ($equal)($current, $after) {
            ActivationSide::After
        } else {
            ActivationSide::Other
        }
    };
}

pub(super) use classify_activation_bytes;
