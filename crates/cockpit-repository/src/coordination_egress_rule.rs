macro_rules! preserve_coordination_result {
    ($result:expr, $projection:expr) => {{
        let (projection, diagnostic) = match $projection {
            Ok(value) => (Some(value), None),
            Err(reason) => (None, Some(reason)),
        };
        ($result, projection, diagnostic)
    }};
}

pub(crate) use preserve_coordination_result;
