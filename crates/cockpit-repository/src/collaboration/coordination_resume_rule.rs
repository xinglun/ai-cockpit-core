macro_rules! selected_for_resume {
    ($target_matches:expr, $generation_matches:expr, $safely_paused:expr) => {
        $target_matches && $generation_matches && $safely_paused
    };
}

pub(super) use selected_for_resume;
