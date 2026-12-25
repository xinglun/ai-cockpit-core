macro_rules! managed_summary_write_preserves_prior {
    ($admission:expr, $current:expr, $before:expr $(,)?) => {
        managed_summary_write_preserves_prior!(
            $admission.is_ok(),
            matches!($current, Some(Ok(prior)) if prior == $before)
        )
    };
    ($current_admission:expr, $exact_prior:expr) => {
        $current_admission && $exact_prior
    };
}

pub(crate) use managed_summary_write_preserves_prior;
