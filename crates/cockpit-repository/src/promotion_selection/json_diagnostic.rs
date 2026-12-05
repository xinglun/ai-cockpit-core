use std::collections::BTreeSet;

enum InvalidJson {
    Syntax(&'static str, usize),
    Duplicate(String),
    Legacy,
}

type ScanResult<T> = Result<T, InvalidJson>;

pub(super) fn diagnostic(text: &str) -> Option<String> {
    let mut reader = Reader { text, cursor: 0 };
    let error = reader.document().err()?;
    match error {
        InvalidJson::Syntax(message, cursor) => {
            let prefix = text.get(..cursor)?;
            let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
            let column = prefix.rsplit('\n').next()?.chars().count() + 1;
            Some(format!(
                "{message}: line {line} column {column} (char {})",
                prefix.chars().count()
            ))
        }
        InvalidJson::Duplicate(key) => Some(format!("duplicate JSON key: {key}")),
        InvalidJson::Legacy => None,
    }
}

struct Reader<'a> {
    text: &'a str,
    cursor: usize,
}

impl Reader<'_> {
    fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.cursor).copied()
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.cursor += 1;
        }
    }

    fn accept(&mut self, byte: u8) -> bool {
        if self.peek() != Some(byte) {
            return false;
        }
        self.cursor += 1;
        true
    }

    fn expect(&mut self, byte: u8, message: &'static str) -> ScanResult<()> {
        if self.accept(byte) {
            Ok(())
        } else {
            Err(InvalidJson::Syntax(message, self.cursor))
        }
    }

    fn document(&mut self) -> ScanResult<()> {
        if self.text.starts_with('\u{feff}') {
            return Err(InvalidJson::Syntax(
                "Unexpected UTF-8 BOM (decode using utf-8-sig)",
                0,
            ));
        }
        self.value(0)?;
        self.whitespace();
        if self.peek().is_some() {
            return Err(InvalidJson::Syntax("Extra data", self.cursor));
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> ScanResult<()> {
        if depth >= 128 {
            return Err(InvalidJson::Legacy);
        }
        self.whitespace();
        match self.peek() {
            Some(b'{') => self.object(depth + 1),
            Some(b'[') => self.array(depth + 1),
            Some(b'"') => self.string(),
            _ => {
                let constants = [
                    b"null".as_slice(),
                    b"true",
                    b"false",
                    b"NaN",
                    b"Infinity",
                    b"-Infinity",
                ];
                if let Some(value) = constants
                    .iter()
                    .find(|value| self.bytes()[self.cursor..].starts_with(value))
                {
                    self.cursor += value.len();
                } else if !self.number() {
                    return Err(InvalidJson::Syntax("Expecting value", self.cursor));
                }
                Ok(())
            }
        }
    }

    fn object(&mut self, depth: usize) -> ScanResult<()> {
        self.cursor += 1;
        self.whitespace();
        if self.accept(b'}') {
            return Ok(());
        }
        let mut keys = BTreeSet::new();
        let mut duplicate = None;
        loop {
            if self.peek() != Some(b'"') {
                return Err(InvalidJson::Syntax(
                    "Expecting property name enclosed in double quotes",
                    self.cursor,
                ));
            }
            let start = self.cursor;
            self.string()?;
            let key = serde_json::from_str::<String>(&self.text[start..self.cursor])
                .map_err(|_| InvalidJson::Legacy)?;
            if !keys.insert(key.clone()) && duplicate.is_none() {
                duplicate = Some(key);
            }
            self.whitespace();
            self.expect(b':', "Expecting ':' delimiter")?;
            self.value(depth)?;
            self.whitespace();
            if self.accept(b'}') {
                return duplicate.map_or(Ok(()), |key| Err(InvalidJson::Duplicate(key)));
            }
            self.expect(b',', "Expecting ',' delimiter")?;
            self.whitespace();
        }
    }

    fn array(&mut self, depth: usize) -> ScanResult<()> {
        self.cursor += 1;
        self.whitespace();
        if self.accept(b']') {
            return Ok(());
        }
        loop {
            self.value(depth)?;
            self.whitespace();
            if self.accept(b']') {
                return Ok(());
            }
            self.expect(b',', "Expecting ',' delimiter")?;
        }
    }

    fn string(&mut self) -> ScanResult<()> {
        let start = self.cursor;
        self.cursor += 1;
        while let Some(byte) = self.peek() {
            match byte {
                b'"' => {
                    self.cursor += 1;
                    return Ok(());
                }
                b'\\' => {
                    let escape = self.cursor;
                    self.cursor += 1;
                    match self.peek() {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                            self.cursor += 1
                        }
                        Some(b'u') => {
                            let end = self.cursor + 5;
                            if !self
                                .bytes()
                                .get(self.cursor + 1..end)
                                .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
                            {
                                return Err(InvalidJson::Syntax(
                                    "Invalid \\uXXXX escape",
                                    self.cursor,
                                ));
                            }
                            self.cursor = end;
                        }
                        Some(_) => return Err(InvalidJson::Syntax("Invalid \\escape", escape)),
                        None => break,
                    }
                }
                0..=31 => {
                    return Err(InvalidJson::Syntax(
                        "Invalid control character at",
                        self.cursor,
                    ));
                }
                _ => self.cursor += 1,
            }
        }
        Err(InvalidJson::Syntax(
            "Unterminated string starting at",
            start,
        ))
    }

    fn consume_digits(&mut self) -> bool {
        let start = self.cursor;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.cursor += 1;
        }
        self.cursor > start
    }

    fn number(&mut self) -> bool {
        let start = self.cursor;
        self.accept(b'-');
        if !self.accept(b'0') && !self.consume_digits() {
            self.cursor = start;
            return false;
        }
        let end_integer = self.cursor;
        if self.accept(b'.') && !self.consume_digits() {
            self.cursor = end_integer;
        }
        let end_mantissa = self.cursor;
        if self.accept(b'e') || self.accept(b'E') {
            if !self.accept(b'+') {
                self.accept(b'-');
            }
            if !self.consume_digits() {
                self.cursor = end_mantissa;
            }
        }
        true
    }
}
