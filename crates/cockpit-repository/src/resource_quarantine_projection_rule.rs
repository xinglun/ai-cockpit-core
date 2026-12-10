macro_rules! resource_reservation_quarantine_projection {
    ($same_repository:expr, $registration_generation:expr, $held_generation:expr) => {{
        let observed = if $same_repository {
            $registration_generation
        } else {
            None
        };
        let quarantined = match observed {
            Some(value) => value != $held_generation,
            None => true,
        };
        (observed, quarantined)
    }};
}

pub(crate) use resource_reservation_quarantine_projection;
