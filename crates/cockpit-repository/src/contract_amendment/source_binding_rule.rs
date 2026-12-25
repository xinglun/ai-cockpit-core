macro_rules! exact_amendment_source {
    ($observed:expr, $expected:expr) => {
        $observed == $expected
    };
}

macro_rules! amendment_request_matches {
    ($stored_request:expr => $received_request:expr, $stored_legacy:expr => $received_legacy:expr) => {
        $stored_request == $received_request
            || match ($stored_legacy, $received_legacy) {
                (Some(stored), Some(received)) => stored == received,
                _ => false,
            }
    };
    ($exact_request:expr, $legacy_supplied:expr, $exact_legacy:expr) => {
        amendment_request_matches!(
            $exact_request => true,
            Some(true) => (if $legacy_supplied { Some($exact_legacy) } else { None })
        )
    };
}

pub(super) use {amendment_request_matches, exact_amendment_source};

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;

    #[test]
    fn source_binding_requires_exact_typed_or_supplied_legacy_digest() {
        let original = Digest::sha256_bytes(b"original request");
        let changed = Digest::sha256_bytes(b"changed request");
        let legacy = Digest::sha256_bytes(b"legacy input");
        let different_legacy = Digest::sha256_bytes(b"another legacy input");
        assert!(super::exact_amendment_source!(&original, &original));
        assert!(!super::exact_amendment_source!(&original, &changed));
        assert!(super::amendment_request_matches!(
            &original => &original, Some(&legacy) => Some(&different_legacy)
        ));
        assert!(super::amendment_request_matches!(
            &original => &changed, Some(&legacy) => Some(&legacy)
        ));
        assert!(!super::amendment_request_matches!(
            &original => &changed, Some(&legacy) => Some(&different_legacy)
        ));
        assert!(!super::amendment_request_matches!(
            &original => &changed, None::<&Digest> => None::<&Digest>
        ));
        assert!(!super::amendment_request_matches!(
            &original => &changed, Some(&legacy) => None::<&Digest>
        ));
        assert!(!super::amendment_request_matches!(
            &original => &changed, None::<&Digest> => Some(&legacy)
        ));
    }
}
