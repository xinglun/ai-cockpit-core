macro_rules! allow_inert_project_rule_template {
    ($initial_primary:expr, $already_present:expr) => {
        $initial_primary && !$already_present
    };
}
pub(crate) use allow_inert_project_rule_template;
