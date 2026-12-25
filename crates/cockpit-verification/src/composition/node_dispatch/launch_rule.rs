macro_rules! may_spawn_with_custody {
    ($pending:expr, observed_custody) => {
        match $pending {
            Ok((group_id, group_identity)) => may_spawn_with_custody!(
                true,
                process_custody_is_occupied!(group_id, group_identity)
            ),
            Err(_) => false,
        }
    };
    ($exact_pending:expr, $occupied:expr) => {
        $exact_pending && !$occupied
    };
}

pub(super) use may_spawn_with_custody;

macro_rules! process_attempt_identity_matches {
    ($recorded_attempt:expr, $requested_attempt:expr, $recorded_owner:expr, $requested_owner:expr, $recorded_node:expr, $requested_node:expr) => {
        $recorded_attempt == $requested_attempt
            && matches!($recorded_owner, Some(owner) if owner == $requested_owner)
            && matches!($recorded_node, Some(node) if node == $requested_node)
    };
}

pub(super) use process_attempt_identity_matches;

macro_rules! process_custody_is_occupied {
    ($group_id:expr, $group_identity:expr) => {
        $group_id.is_some() || $group_identity.is_some()
    };
}

pub(super) use process_custody_is_occupied;

macro_rules! process_launch_node_matches {
    ($requested:expr, $expected:expr) => {
        $requested == $expected
    };
}
pub(super) use process_launch_node_matches;

macro_rules! inactive_process_group_matches {
    ($recorded:expr, $requested:expr) => {
        $recorded == Some($requested)
    };
}
pub(super) use inactive_process_group_matches;

macro_rules! process_callback_allowed {
    ($active:expr, $recorded:expr, $identity:expr, $requested:expr) => {
        if $active {
            !process_custody_is_occupied!($recorded, $identity)
        } else {
            inactive_process_group_matches!($recorded, $requested)
        }
    };
}
pub(super) use process_callback_allowed;
