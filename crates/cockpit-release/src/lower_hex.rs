pub(crate) fn has_width(value: &str, widths: &[usize]) -> bool {
    widths.contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    #[test]
    fn independent_release_wire_widths_do_not_expand_accepted_grammar() {
        for width in [40, 64] {
            assert!(super::has_width(&"a0".repeat(width / 2), &[width]));
            assert!(super::has_width(&"0".repeat(width), &[width]));
            assert!(!super::has_width(&"A0".repeat(width / 2), &[width]));
            assert!(!super::has_width(&"0".repeat(width - 1), &[width]));
            assert!(!super::has_width(&"g".repeat(width), &[width]));
        }
        assert!(!super::has_width(&"a".repeat(64), &[40]));
        assert!(!super::has_width(&"a".repeat(40), &[64]));
    }
}
