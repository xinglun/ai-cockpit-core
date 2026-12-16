macro_rules! prepare_project_rule_review {
    ($execution:expr, $scope:expr) => {
        $execution && $scope
    };
}
pub(crate) use prepare_project_rule_review;
