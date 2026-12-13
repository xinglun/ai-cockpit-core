macro_rules! admit_prerequisite_observation {
    ($inside_shared_deadline:expr, $complete_native_observation:expr) => {
        $inside_shared_deadline && $complete_native_observation
    };
}

pub(super) use admit_prerequisite_observation;

macro_rules! permit_automatic_managed_preflight {
    ($verification_ready:expr, $explicit_preflight_admitted:expr, $prepared_retry_held:expr) => {
        !$verification_ready && $explicit_preflight_admitted && !$prepared_retry_held
    };
}

pub(super) use permit_automatic_managed_preflight;
