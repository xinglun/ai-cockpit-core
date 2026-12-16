macro_rules! exact_reviewed_git_commit {
    ($parent:expr, $tree:expr, $rules:expr, $revision:expr) => {
        $parent && $tree && $rules && $revision
    };
}
pub(super) use exact_reviewed_git_commit;
macro_rules! same_reviewed_remote_base {
    ($approved_tip:expr, $observed_tip:expr, $rule_bytes:expr) => {
        $approved_tip && $observed_tip && $rule_bytes
    };
}
pub(super) use same_reviewed_remote_base;

macro_rules! same_rule_push_target {
    ($repository:expr, $endpoint:expr, $reference:expr) => {
        $repository && $endpoint && $reference
    };
}
pub(super) use same_rule_push_target;
macro_rules! confirmed_rule_push {
    ($target:expr, $tip:expr, $bytes:expr) => {
        $target && $tip && $bytes
    };
}
pub(super) use confirmed_rule_push;

macro_rules! final_rule_send_is_authorized {
    ($target_current:expr, $prior_tip_current:expr, $scope_current:expr) => {
        $target_current && $prior_tip_current && $scope_current
    };
}
pub(super) use final_rule_send_is_authorized;
