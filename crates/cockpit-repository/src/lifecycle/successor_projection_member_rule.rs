macro_rules! successor_projection_member_route {
    ($projected:expr, $before:expr) => {{
        let projected = $projected;
        (projected, !projected && $before)
    }};
}

pub(crate) use successor_projection_member_route;
