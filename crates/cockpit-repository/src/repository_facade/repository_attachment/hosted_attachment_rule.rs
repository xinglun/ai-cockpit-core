macro_rules! hosted_attachment_matches {
    ($identity:expr, $expected:expr) => {
        match $identity {
            Some(observed) if observed == *($expected) => Some(observed),
            _ => None,
        }
    };
}

pub(crate) use hosted_attachment_matches;
