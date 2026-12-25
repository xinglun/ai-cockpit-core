macro_rules! reconcile_timed_out_descendant_fallback {
    ($descendant_only:expr, $same_terminal_node:expr, $verified_kernel_boundary:expr, $bound_managed_stop:expr) => {
        $descendant_only && $same_terminal_node && $verified_kernel_boundary && $bound_managed_stop
    };
}

pub(super) use reconcile_timed_out_descendant_fallback;

macro_rules! terminal_node_custody_matches {
    ($spawned:expr, $reused:expr, $timed_out:expr, $active_node:expr, $terminal_node:expr) => {
        $spawned && !$reused && $timed_out
            && matches!($active_node, Some(active) if active == $terminal_node)
    };
}

pub(super) use terminal_node_custody_matches;

macro_rules! terminal_group_custody_matches {
    ($active_group:expr, $group_id:expr, $leader:expr, $leader_ticks:expr, $group_session:expr, $supervisor_session:expr, $supervisor_group:expr) => {{
        let group_id = $group_id;
        matches!($active_group, Some(active) if active == group_id)
            && $leader == group_id
            && $leader_ticks > 0
            && matches!($supervisor_session, Some(session) if session == $group_session)
            && matches!($supervisor_group, Some(supervisor) if supervisor != group_id)
    }};
}

pub(super) use terminal_group_custody_matches;
