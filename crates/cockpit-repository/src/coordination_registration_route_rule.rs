macro_rules! registration_update_route {
    ($same_registration:expr, $stored_generation:expr, $requested_generation:expr) => {{
        let same = $same_registration;
        (same, !same && $requested_generation > $stored_generation)
    }};
}

pub(super) use registration_update_route;
