macro_rules! work_item_retry_summary_route {
    ($checkpointed:expr, $finish_ready:expr, $finish_retry_admitted:expr) => {{
        let reset_finish = $finish_ready && $finish_retry_admitted;
        ($checkpointed || reset_finish, reset_finish)
    }};
}

pub(crate) use work_item_retry_summary_route;
