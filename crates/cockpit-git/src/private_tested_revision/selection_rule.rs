macro_rules! exact_optional_identity {
    ($observed:expr, $expected:expr, $equal:expr) => {
        match $observed {
            Some(observed) => ($equal)(observed, $expected),
            None => false,
        }
    };
}
pub(super) use exact_optional_identity;

macro_rules! matches_private_commit_content {
    ($observed_tree:expr, $expected_tree:expr, $parents:expr, $expected_parent:expr, $equal:expr, $single_parent:expr) => {
        ($equal)($observed_tree, $expected_tree)
            && exact_optional_identity!(($single_parent)($parents), $expected_parent, $equal)
    };
}
pub(super) use matches_private_commit_content;

macro_rules! private_head_still_current {
    ($observed:expr, $rechecked:expr, $equal:expr) => {
        ($equal)($observed, $rechecked)
    };
}
pub(super) use private_head_still_current;

macro_rules! matches_private_revision {
    (typed, $observed_head:expr, $expected_head:expr, $observed_tree:expr, $expected_tree:expr, $parents:expr, $expected_parent:expr, $equal:expr, $single_parent:expr) => {
        ($equal)($observed_head, $expected_head)
            && matches_private_commit_content!(
                $observed_tree,
                $expected_tree,
                $parents,
                $expected_parent,
                $equal,
                $single_parent
            )
    };
    ($head:expr, $tree:expr, $parent:expr) => {
        $head && $tree && $parent
    };
}

pub(crate) use matches_private_revision;

macro_rules! final_commit_at_reviewed_source {
    (typed, $current:expr, $expected:expr, $revision:expr, $tested:expr, $equal:expr, $head_equal:expr) => {{
        let current = $current;
        let expected = $expected;
        final_commit_at_reviewed_source!(
            ($equal)(&current.repository_root, &expected.repository_root)
                && ($equal)(&current.git_dir, &expected.git_dir)
                && ($equal)(&current.common_dir, &expected.common_dir),
            ($equal)(&current.branch, &expected.branch),
            ($head_equal)(&current.head, $revision),
            !($equal)($revision, $tested)
        )
    }};
    ($same_checkout:expr, $same_branch:expr, $final_head:expr, $not_test_commit:expr) => {
        $same_checkout && $same_branch && $final_head && $not_test_commit
    };
}
pub(super) use final_commit_at_reviewed_source;

macro_rules! local_ordinary_send_ready {
    (typed, $bare:expr, $source:expr, $prior:expr, $expected:expr, $private_config:expr, $target:expr, $now:expr, $deadline:expr, $equal:expr) => {
        local_ordinary_send_ready!(
            $bare,
            $source,
            exact_optional_identity!($prior, $expected, $equal),
            $private_config,
            $target,
            $now < $deadline
        )
    };
    ($bare:expr, $source:expr, $prior:expr, $private_config:expr, $target:expr, $time:expr) => {
        $bare && $source && $prior && $private_config && $target && $time
    };
}
pub(super) use local_ordinary_send_ready;

macro_rules! final_authority_send_ready {
    ($authority:expr, $current_transport:expr, $current_source:expr, $current_private_config:expr, $current_target:expr, $now:expr, $deadline:expr) => {
        $authority
            && $current_transport
            && $current_source
            && $current_private_config
            && $current_target
            && $now < $deadline
    };
}
pub(super) use final_authority_send_ready;
