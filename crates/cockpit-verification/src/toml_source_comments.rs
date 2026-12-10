pub const TOML_SOURCE_BYTE_LIMIT: usize = 1024 * 1024;

#[derive(Clone, Copy)]
struct StringToken {
    quote: u8,
    multiline: bool,
}

pub fn toml_comment_lines(source: &str) -> Result<Vec<usize>, String> {
    let bytes = source.as_bytes();
    if bytes.len() > TOML_SOURCE_BYTE_LIMIT || bytes.contains(&0) {
        return Err("TOML source exceeds the byte budget or contains NUL".into());
    }
    let mut comments = Vec::new();
    let mut token = None::<StringToken>;
    let mut line = 1;
    let mut offset = 0;
    while let Some(&byte) = bytes.get(offset) {
        if matches!(byte, b'\r' | b'\n') {
            if token.is_some_and(|string| !string.multiline) {
                return Err(format!("newline in TOML single-line string at line {line}"));
            }
            if byte == b'\r' {
                if bytes.get(offset + 1) != Some(&b'\n') {
                    return Err(format!("bare carriage return in TOML at line {line}"));
                }
                offset += 1;
            }
            line += 1;
        } else if let Some(string) = token {
            if string.quote == b'"' && byte == b'\\' {
                let next = bytes
                    .get(offset + 1)
                    .ok_or_else(|| format!("unterminated TOML escape at line {line}"))?;
                if !matches!(next, b'\r' | b'\n') {
                    offset += 1;
                }
            } else if byte == string.quote {
                if !string.multiline {
                    token = None;
                } else if bytes[offset..].starts_with(&[byte; 3]) {
                    let quotes = bytes[offset..]
                        .iter()
                        .take_while(|&&candidate| candidate == byte)
                        .count();
                    if quotes > 5 {
                        return Err(format!(
                            "too many TOML string closing quotes at line {line}"
                        ));
                    }
                    token = None;
                    offset += quotes - 1;
                }
            }
        } else if matches!(byte, b'"' | b'\'') {
            let multiline = bytes[offset..].starts_with(&[byte; 3]);
            token = Some(StringToken {
                quote: byte,
                multiline,
            });
            if multiline {
                offset += 2;
            }
        } else if byte == b'#' {
            comments.push(line);
            while bytes
                .get(offset + 1)
                .is_some_and(|next| !matches!(next, b'\r' | b'\n'))
            {
                offset += 1;
            }
        }
        offset += 1;
    }
    if token.is_some() {
        return Err(format!("unterminated TOML string at line {line}"));
    }
    Ok(comments)
}

#[cfg(test)]
mod tests {
    use super::toml_comment_lines;

    #[test]
    fn reports_full_line_and_inline_comments_but_not_string_contents() {
        let source = r####"# preamble
"key#inline" = "quote: \"; slash: \\; hash: #" # trailing
'key#literal' = 'a # value'
one = { "y#z" = "#", 'a#b' = 'x#y' }
many = [
  "#", '##', # nested comment
]
last = 1 # no ending newline"####;
        assert_eq!(toml_comment_lines(source).unwrap(), [1, 2, 6, 8]);
    }

    #[test]
    fn preserves_hashes_in_multiline_strings_with_crlf_and_escaped_quotes() {
        let source = concat!(
            "basic = \"\"\"\r\n",
            "# basic string, not a comment\r\n",
            "escaped ",
            "\\",
            "\"\"\"",
            "\r\n",
            "\"\"\"\" # close with one retained quote\r\n",
            "literal = '''\r\n",
            "# literal string, not a comment\r\n",
            "''''' # close with two retained quotes\r\n",
            "# top-level\r\n",
        );
        assert_eq!(toml_comment_lines(&source).unwrap(), [4, 7, 8]);
    }

    #[test]
    fn respects_empty_strings_and_backslash_line_continuations() {
        let source = concat!(
            "empty_basic = \"\" # one\r\n",
            "empty_literal = '' # two\n",
            "empty_multi = \"\"\"\"\"\" # three\n",
            "continued = \"\"\"go \\\r\n",
            " # not a comment\r\n",
            " \"\"\" # four",
        );
        assert_eq!(toml_comment_lines(source).unwrap(), [1, 2, 3, 6]);
    }

    #[test]
    fn rejects_unterminated_strings_that_could_hide_a_comment() {
        for source in [
            "a = \"not closed\n# suspicious",
            "a = 'not closed\n# suspicious",
            "a = \"\"\"not closed\n# suspicious",
            "a = '''not closed\n# suspicious",
            "a = \"trailing slash\\",
            "a = \"continued\\\n# suspicious",
        ] {
            assert!(toml_comment_lines(source).is_err(), "{source:?}");
        }
    }
}
