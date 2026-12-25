#[macro_export]
macro_rules! retained_record_route {
    ($requested:expr, $enrolled:expr) => {
        match ($requested, $enrolled) {
            (true, true) => Ok(true),
            (true, false) => Err(()),
            (false, _) => Ok(false),
        }
    };
}

#[macro_export]
macro_rules! retained_record_exact_request {
    ($requested:expr, $enrolled:expr) => {{
        let requested = $requested;
        match $crate::retained_record_route!(requested.is_some(), $enrolled) {
            Ok(_) => Ok(requested),
            Err(()) => Err(()),
        }
    }};
}
