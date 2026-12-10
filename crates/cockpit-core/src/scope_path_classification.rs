macro_rules! scope_path_blockers {
    ($included:expr, $excluded:expr) => {{ (!$included, !matches!($excluded, Some(false))) }};
}

pub(crate) use scope_path_blockers;
