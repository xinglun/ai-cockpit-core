use saphyr_parser::{Event, Input, Parser, StrInput, input::SkipTabs};

const EVENT_LIMIT: usize = 100_000;

struct CommentInput<'source, 'result> {
    input: StrInput<'source>,
    remaining: &'source str,
    line: usize,
    previous_cr: bool,
    comments: &'result mut Vec<usize>,
}

impl CommentInput<'_, '_> {
    fn advance(&mut self, count: usize, comment_whitespace: bool) {
        let end = self
            .remaining
            .char_indices()
            .nth(count)
            .map_or(self.remaining.len(), |(offset, _)| offset);
        let (consumed, remaining) = self.remaining.split_at(end);
        if comment_whitespace && consumed.as_bytes().contains(&b'#') {
            self.comments.push(self.line);
        }
        for byte in consumed.bytes() {
            if byte == b'\r' || (byte == b'\n' && !self.previous_cr) {
                self.line += 1;
            }
            self.previous_cr = byte == b'\r';
        }
        self.remaining = remaining;
    }
}

impl Input for CommentInput<'_, '_> {
    fn lookahead(&mut self, count: usize) {
        self.input.lookahead(count);
    }

    fn buflen(&self) -> usize {
        self.input.buflen()
    }

    fn bufmaxlen(&self) -> usize {
        self.input.bufmaxlen()
    }

    fn raw_read_ch(&mut self) -> char {
        let value = self.input.raw_read_ch();
        self.advance(1, false);
        value
    }

    fn raw_read_non_breakz_ch(&mut self) -> Option<char> {
        let value = self.input.raw_read_non_breakz_ch()?;
        self.advance(1, false);
        Some(value)
    }

    fn skip(&mut self) {
        self.input.skip();
        self.advance(1, false);
    }

    fn skip_n(&mut self, count: usize) {
        self.input.skip_n(count);
        self.advance(count, false);
    }

    fn peek(&self) -> char {
        self.input.peek()
    }

    fn peek_nth(&self, index: usize) -> char {
        self.input.peek_nth(index)
    }

    fn peek_opt(&self) -> Option<char> {
        self.input.peek_opt()
    }

    fn skip_ws_to_eol(&mut self, tabs: SkipTabs) -> (usize, Result<SkipTabs, &'static str>) {
        let result = self.input.skip_ws_to_eol(tabs);
        self.advance(result.0, result.1.is_ok());
        result
    }

    fn skip_while_non_breakz(&mut self) -> usize {
        let count = self.input.skip_while_non_breakz();
        self.advance(count, true);
        count
    }
}

pub fn yaml_comment_lines(source: &str) -> Result<Vec<usize>, String> {
    if source.len() > crate::workflow_structure::BYTE_LIMIT || source.as_bytes().contains(&0) {
        return Err("YAML source exceeds the byte budget or contains NUL".into());
    }
    let mut lines = Vec::new();
    let input = CommentInput {
        input: StrInput::new(source),
        remaining: source,
        line: 1,
        previous_cr: false,
        comments: &mut lines,
    };
    for (index, event) in Parser::new(input).enumerate() {
        if index >= EVENT_LIMIT {
            return Err("YAML source exceeds the parser event budget".into());
        }
        if matches!(
            event.map_err(|error| error.to_string())?.0,
            Event::StreamEnd
        ) {
            lines.sort_unstable();
            lines.dedup();
            return Ok(lines);
        }
    }
    Err("YAML source ended without a complete parser stream".into())
}

#[cfg(test)]
mod tests {
    use super::yaml_comment_lines;

    #[test]
    fn tokenizer_distinguishes_embedded_hashes_from_real_comments() {
        let input = concat!(
            "\u{feff}# start\r\n",
            "items: [abc#part, '合 # value', \"escaped \\\"quote\\\" # value\"] # flow\r\n",
            "shell: |2- # header\r\n",
            "  # byte content\r\n",
            "  echo x # embedded\r\n",
            "quoted: 'first\r\n",
            "  # still quoted' # last\r\n",
            "# eof",
        );
        assert_eq!(yaml_comment_lines(input).unwrap(), [1, 2, 3, 7, 8]);
        assert_eq!(
            yaml_comment_lines("key: abc#xyz\r# old newline\r").unwrap(),
            [2]
        );
    }

    #[test]
    fn malformed_yaml_is_not_reported_as_clean() {
        assert!(yaml_comment_lines("key: \"unfinished").is_err());
        assert!(yaml_comment_lines("key: valid\0\n# hidden").is_err());
    }
}
