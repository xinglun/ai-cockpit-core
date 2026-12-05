macro_rules! checked_workspace_timeout {
    () => {
        900_u64
    };
    ($requested:expr) => {{
        let requested = $requested;
        if requested != 0 && requested <= checked_workspace_timeout!() {
            Some(requested)
        } else {
            None
        }
    }};
}

pub(super) use checked_workspace_timeout;
