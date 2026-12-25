macro_rules! target_allows_start {
    ($observed:expr => $expected:expr) => {
        match $observed {
            Ok(actual) => actual == $expected,
            Err(_) => false,
        }
    };
    ($known:expr, $matches_expected:expr) => {
        target_allows_start!(if $known { Ok($matches_expected) } else { Err(()) } => true)
    };
}

pub(crate) use target_allows_start;

#[cfg(test)]
mod tests {
    #[test]
    fn typed_target_observation_requires_exact_known_commit() {
        let expected = String::from("target");
        let current: Result<String, String> = Ok(expected.clone());
        let changed: Result<String, String> = Ok(String::from("other"));
        let unavailable: Result<String, String> = Err(String::from("unknown"));
        assert!(super::target_allows_start!(current.as_ref() => &expected));
        assert!(!super::target_allows_start!(changed.as_ref() => &expected));
        assert!(!super::target_allows_start!(unavailable.as_ref() => &expected));
        assert!(matches!(unavailable, Err(reason) if reason == "unknown"));
    }
}
