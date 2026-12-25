pub fn normalize_text_line_endings(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
#[test]
fn text_line_endings_keep_content_and_single_logical_line_breaks() {
    for (input, expected) in [
        ("", ""),
        ("a\nb\n", "a\nb\n"),
        ("a\r\nb\r", "a\nb\n"),
        ("\r\r\n", "\n\n"),
        ("日本\r\n中文\rEnglish\n", "日本\n中文\nEnglish\n"),
        ("a\u{85}b\u{2028}c", "a\u{85}b\u{2028}c"),
    ] {
        assert_eq!(normalize_text_line_endings(input), expected);
        assert_eq!(normalize_text_line_endings(expected), expected);
    }
}
