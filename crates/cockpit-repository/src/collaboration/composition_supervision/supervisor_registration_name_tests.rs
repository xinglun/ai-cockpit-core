use super::portable_supervisor_digest_component;

#[test]
fn portable_digest_sequence_matches_original_byte_to_char_mapping() {
    let previous = |digest: &str| -> String {
        digest
            .bytes()
            .map(|byte| if byte == b':' { b'-' } else { byte })
            .map(char::from)
            .collect()
    };
    for scalar in 0u8..=u8::MAX {
        let input = char::from(scalar).to_string();
        assert_eq!(
            portable_supervisor_digest_component(&input),
            previous(&input)
        );
    }
    for input in ["", "sha256:", "a:f", "a-b", "日:é", "🚀:a"] {
        assert_eq!(portable_supervisor_digest_component(input), previous(input));
    }
    let mut unique = std::collections::BTreeSet::new();
    for value in 0u16..=1023 {
        let input = format!("sha256:{value:064x}");
        let encoded = portable_supervisor_digest_component(&input);
        assert_eq!(encoded, previous(&input));
        assert_eq!(encoded.len(), 71);
        assert!(encoded.starts_with("sha256-"));
        assert_eq!(&encoded[7..], &input[7..]);
        assert!(
            encoded
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        );
        assert!(unique.insert(encoded));
    }
    assert_eq!(unique.len(), 1024);
}
