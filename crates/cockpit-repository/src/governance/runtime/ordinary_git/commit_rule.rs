macro_rules! exact_reviewed_git_commit {
    ($parent:expr, $tree:expr, $expected_tree:expr, $rules:expr, $expected_rules:expr, $revision:expr $(,)?) => {
        exact_reviewed_git_commit!(
            $parent,
            $tree == $expected_tree,
            $rules == $expected_rules,
            $revision
        )
    };
    ($parent:expr, $tree:expr, $rules:expr, $revision:expr) => {
        $parent && $tree && $rules && $revision
    };
}
pub(super) use exact_reviewed_git_commit;
macro_rules! same_reviewed_remote_base {
    ($actual_tip:expr, $approved_tip:expr, $observed_tip:expr, $actual_rule:expr, $observed_rule:expr $(,)?) => {
        same_reviewed_remote_base!(
            $actual_tip == $approved_tip,
            $actual_tip == $observed_tip,
            $actual_rule == $observed_rule
        )
    };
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
    ($target:expr, $tip:expr, $expected_tip:expr, $rule:expr, $expected_rule:expr $(,)?) => {
        confirmed_rule_push!(
            $target,
            $tip == $expected_tip,
            $rule == Some($expected_rule)
        )
    };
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

macro_rules! reconcile_trusted_remote_rule_state {
    ($trusted:expr, $remote:expr, $equal:expr) => {{
        let trusted = $trusted;
        match (&trusted, &$remote) {
            (RuleWriteState::Unknown | RuleWriteState::ObservedConflict, _) => trusted,
            (RuleWriteState::NeverPublished, None) => trusted,
            (RuleWriteState::Published(expected), Some(actual)) if ($equal)(expected, actual) => {
                trusted
            }
            _ => RuleWriteState::ObservedConflict,
        }
    }};
}

pub(crate) use reconcile_trusted_remote_rule_state;
