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
