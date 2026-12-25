macro_rules! may_publish_backfill {
    (
        $pinned_directory:expr => $reachable_directory:expr,
        $pinned_lock:expr => $reachable_lock:expr,
        $observed_generation:expr => $current_generation:expr
    ) => {{
        let pinned_directory = $pinned_directory;
        let reachable_directory = $reachable_directory;
        let lock_matches = match ($pinned_lock, $reachable_lock) {
            (Some(pinned), Some(reachable)) => pinned.0 == reachable.0 && pinned.1 == reachable.1,
            _ => false,
        };
        let generation_matches = match ($observed_generation, $current_generation) {
            (Some(observed), Some(current)) => observed.0 == current.0 && observed.1 == current.1,
            (None, None) => true,
            _ => false,
        };
        pinned_directory.0 == reachable_directory.0
            && pinned_directory.1 == reachable_directory.1
            && lock_matches
            && generation_matches
    }};
}

pub(super) use may_publish_backfill;
