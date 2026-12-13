macro_rules! managed_summary_write_preserves_prior {
    ($current_admission:expr, $exact_prior:expr) => {
        $current_admission && $exact_prior
    };
}

pub(crate) use managed_summary_write_preserves_prior;
