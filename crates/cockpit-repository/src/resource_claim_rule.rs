macro_rules! resource_claims_conflict {
    ($same:expr, $request_exclusive:expr, $held_exclusive:expr, $request_serial:expr, $held_serial:expr) => {
        $same && ($request_exclusive || $held_exclusive || $request_serial || $held_serial)
    };
}

pub(crate) use resource_claims_conflict;
