use super::version_rule::{
    predecessor_decimal_component, predecessor_decimal_digit, predecessor_tag_version,
    predecessor_version_array,
};

macro_rules! native_expr {
    ($expression:expr) => {
        $expression
    };
}
fn component(bytes: &[u8], start: usize) -> Option<(u64, usize)> {
    predecessor_decimal_component!(
        native_expr,
        bytes,
        start,
        i,
        value,
        next_value,
        [],
        [],
        [],
        [],
        [],
        []
    )
}
fn tag_version(bytes: &[u8]) -> Option<(u64, u64, u64)> {
    predecessor_tag_version!(
        native_expr,
        bytes,
        a,
        i,
        b,
        j,
        c,
        k,
        parsed,
        [],
        [],
        [],
        [],
        [],
        [],
        [],
        []
    )
}
pub(super) fn version(tag: &str) -> Option<[u64; 3]> {
    predecessor_version_array!(tag_version(tag.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn old_version(tag: &str) -> Option<[u64; 3]> {
        let mut parts = tag.strip_prefix('v')?.split('.');
        let mut number = || {
            let part = parts.next()?;
            if part.is_empty()
                || !part.bytes().all(|value| value.is_ascii_digit())
                || part.len() > 1 && part.starts_with('0')
            {
                return None;
            }
            part.parse().ok()
        };
        let version = [number()?, number()?, number()?];
        parts.next().is_none().then_some(version)
    }

    fn check_tag(tag: &str, count: &mut usize) {
        assert_eq!(old_version(tag), version(tag), "{tag:?}");
        *count += 1;
    }
    fn alphabet_scan(prefix: &mut String, depth: usize, count: &mut usize) {
        check_tag(prefix, count);
        if depth == 0 {
            return;
        }
        for c in ['v', '0', '1', '9', '.', '-', ' ', '界', '\0'] {
            prefix.push(c);
            alphabet_scan(prefix, depth - 1, count);
            prefix.pop();
        }
    }

    #[test]
    fn shared_version_grammar_matches_previous_native_parser() {
        let mut count = 0;
        alphabet_scan(&mut String::new(), 6, &mut count);
        let edge = [
            "",
            "0",
            "1",
            "00",
            "01",
            "18446744073709551614",
            "18446744073709551615",
            "18446744073709551616",
            "9999999999999999999999999999999999999999999999999999999999",
            "１",
            "-1",
            "+0",
            " 1",
            "1 ",
            "١",
            "\0",
            "1e3",
        ];
        for a in edge {
            for b in edge {
                for c in edge {
                    let tag = format!("v{a}.{b}.{c}");
                    check_tag(&tag, &mut count);
                }
            }
        }
        for major in 0..15 {
            for minor in 0..15 {
                for patch in 0..15 {
                    let tag = format!("v{major}.{minor}.{patch}");
                    check_tag(&tag, &mut count);
                }
            }
        }
        for tag in [
            "v1.2",
            "v1.2.3.4",
            "V1.2.3",
            "v.1.2.3",
            "v1.2.3.",
            "v000000000000000000000000000000.0.0",
            "v1.2.3\n",
        ] {
            check_tag(tag, &mut count);
        }
        assert_eq!(count, 606166);
    }
}
