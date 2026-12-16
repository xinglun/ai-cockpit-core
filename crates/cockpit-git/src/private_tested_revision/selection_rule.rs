macro_rules! matches_private_revision {
    ($head:expr, $tree:expr, $parent:expr) => {
        $head && $tree && $parent
    };
}

pub(crate) use matches_private_revision;

macro_rules! final_commit_at_reviewed_source {
    ($same_checkout:expr, $same_branch:expr, $final_head:expr, $not_test_commit:expr) => {
        $same_checkout && $same_branch && $final_head && $not_test_commit
    };
}
pub(super) use final_commit_at_reviewed_source;

macro_rules! local_ordinary_send_ready {
    ($bare:expr, $source:expr, $prior:expr, $private_config:expr, $target:expr, $time:expr) => {
        $bare && $source && $prior && $private_config && $target && $time
    };
}
pub(super) use local_ordinary_send_ready;
