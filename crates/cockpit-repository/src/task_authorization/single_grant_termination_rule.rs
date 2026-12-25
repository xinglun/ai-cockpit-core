macro_rules! single_grant_termination_route {
    ($exact_grant:expr, $read_stored:expr, $existing:ident => $same_request:expr) => {
        match $exact_grant {
            Err(error) => Err(error),
            Ok(()) => match $read_stored {
                Err(error) => Err(error),
                Ok(None) => Ok((true, None)),
                Ok(Some($existing)) if $same_request => Ok((false, Some($existing))),
                Ok(Some(_)) => Ok((false, None)),
            },
        }
    };
}

pub(super) use single_grant_termination_route;
