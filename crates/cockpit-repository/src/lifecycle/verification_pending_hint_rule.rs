macro_rules! show_exact_pending_attempt {
    ($acquired_authorized_reader:expr, $exact_current_recording:expr) => {
        $acquired_authorized_reader && $exact_current_recording
    };
}

pub(super) use show_exact_pending_attempt;
