macro_rules! batch_inspection_route {
    ($reserved:expr, $prior:expr, $replayed:ident => $exact:expr, $observed:ident => $uncertain:expr) => {
        match $reserved {
            Err(error) => Err(error),
            Ok(()) => Ok(match $prior {
                Some($replayed) if $exact => (false, Some($replayed)),
                Some($observed) if $uncertain => (true, None),
                _ => (false, None),
            }),
        }
    };
}

pub(super) use batch_inspection_route;
