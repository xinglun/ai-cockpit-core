macro_rules! candidate_source_path_allowed {
    ($rule_only:expr, $managed:expr, $exact_rule_path:expr) => {
        if $rule_only {
            $exact_rule_path
        } else {
            !$managed
        }
    };
}
pub(super) use candidate_source_path_allowed;
