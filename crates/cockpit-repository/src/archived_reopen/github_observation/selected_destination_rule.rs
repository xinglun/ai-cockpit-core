macro_rules! may_observe_legacy_reopen {
    ($nonprovisional:expr, $review:expr, $source:expr, $matching_project:expr $(,)?) => {{
        let review = $review;
        may_observe_legacy_reopen!(
            $nonprovisional,
            review.is_some(),
            match (review, $source) {
                (Some(review), Some(source)) => ($matching_project)(review, source),
                _ => false,
            }
        )
    }};
    ($nonprovisional:expr, $supported_bound_provider:expr, $unique_matching_fetch_url:expr) => {
        $nonprovisional && $supported_bound_provider && $unique_matching_fetch_url
    };
}
pub(crate) use may_observe_legacy_reopen;
