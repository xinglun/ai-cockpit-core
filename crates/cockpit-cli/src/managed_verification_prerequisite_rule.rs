macro_rules! admit_prerequisite_observation {
    ($inside_shared_deadline:expr, $complete_native_observation:expr) => {
        $inside_shared_deadline && $complete_native_observation
    };
}

pub(super) use admit_prerequisite_observation;
