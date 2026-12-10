macro_rules! batch_termination_route {
    ($prior:expr, $existing:ident => $same_decision:expr, $same_reason:expr) => {
        match $prior {
            None => (true, None),
            Some($existing) if $same_decision && $same_reason => (false, Some($existing)),
            Some(_) => (false, None),
        }
    };
}

pub(super) use batch_termination_route;
