#[path = "lower_hex_rule.rs"]
mod lower_hex_rule;
use lower_hex_rule::{lower_hex_byte, lower_hex_scan, lower_hex_width_scan};

macro_rules! native_parser {
    ($($body:tt)*) => { $($body)* };
}

fn ascii_hex(byte: u8) -> bool {
    lower_hex_byte!(byte)
}

fn all_lower_hex_from(bytes: &[u8], start: usize) -> bool {
    lower_hex_scan!(native_parser, bytes, start, index, [])
}

fn has_width_bytes(bytes: &[u8], widths: &[usize]) -> bool {
    lower_hex_width_scan!(native_parser, bytes, widths, index, [])
}

pub fn has_width(value: &str, widths: &[usize]) -> bool {
    has_width_bytes(value.as_bytes(), widths)
}

#[cfg(test)]
mod tests {
    use super::has_width_bytes;

    #[test]
    fn shared_byte_parser_matches_previous_byte_grammar() {
        for len in [0, 1, 39, 40, 41, 63, 64, 65] {
            for index in 0..len {
                for byte in u8::MIN..=u8::MAX {
                    let mut value = vec![b'f'; len];
                    value[index] = byte;
                    for widths in [&[][..], &[0], &[40], &[64], &[40, 64], &[64, 64]] {
                        let expected = widths.contains(&value.len())
                            && value
                                .iter()
                                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte));
                        assert_eq!(has_width_bytes(&value, widths), expected);
                    }
                }
            }
        }
        assert!(has_width_bytes(&[], &[0]));
        assert!(!has_width_bytes(&[], &[]));
    }
}
