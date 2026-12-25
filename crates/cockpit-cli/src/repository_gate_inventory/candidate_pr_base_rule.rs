#[macro_export]
macro_rules! resolve_candidate_pr_base {
    ($explicit:expr, |$value:ident| $resolve_explicit:expr, $resolve_bound:expr) => {
        match $explicit {
            Some($value) => $resolve_explicit,
            None => $resolve_bound,
        }
    };
}

#[macro_export]
macro_rules! candidate_preflight_stages {
    ($pr_stage:expr, $release_stage:expr) => {
        [$pr_stage, Some($release_stage)]
    };
}

#[macro_export]
macro_rules! candidate_bound_merge_base {
    ($tip:expr, $candidate:expr, |$observed_tip:ident, $observed_candidate:ident| $resolve:expr) => {{
        let $observed_tip = $tip;
        let $observed_candidate = $candidate;
        $resolve
    }};
}
