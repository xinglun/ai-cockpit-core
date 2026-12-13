macro_rules! hosted_attachment_matches {
    ($identity:expr, $observed:ident, $matches:expr) => {
        match $identity {
            Some($observed) if $matches => Some($observed),
            _ => None,
        }
    };
}

pub(crate) use hosted_attachment_matches;
