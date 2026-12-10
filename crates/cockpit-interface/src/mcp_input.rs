use serde_json::{Map, Value};

pub struct McpInputDescriptor {
    schema: Value,
}

impl McpInputDescriptor {
    pub fn declared(schema: Value) -> Self {
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
        assert!(schema["properties"].is_object());
        Self { schema }
    }

    pub fn schema(&self) -> &Value {
        &self.schema
    }

    pub fn first_unknown_field<'a>(&self, input: &'a Map<String, Value>) -> Option<&'a str> {
        let properties = self.schema["properties"]
            .as_object()
            .expect("declared properties");
        input
            .keys()
            .find(|key| !properties.contains_key(*key))
            .map(String::as_str)
    }
}

pub mod work_item_start;

pub const NON_BLANK_PATTERN: &str =
    r"[^\u0009-\u000D\u0020\u0085\u00A0\u1680\u2000-\u200A\u2028\u2029\u202F\u205F\u3000]";

#[cfg(test)]
mod non_blank_contract_tests {
    use super::NON_BLANK_PATTERN;

    #[test]
    fn non_blank_schema_matches_rust_whitespace_for_every_unicode_scalar() {
        let bracket = NON_BLANK_PATTERN
            .strip_prefix("[^")
            .unwrap()
            .strip_suffix(']')
            .unwrap();
        let chunks: Vec<_> = bracket.split(r"\u").skip(1).collect();
        let mut whitespace = Vec::new();
        let mut parts = chunks.iter();
        while let Some(part) = parts.next() {
            let (begin, end) = match part.strip_suffix('-') {
                Some(begin) => (begin, *parts.next().unwrap()),
                None => (*part, *part),
            };
            whitespace.push((
                u32::from_str_radix(begin, 16).unwrap(),
                u32::from_str_radix(end, 16).unwrap(),
            ));
        }
        for number in 0..=char::MAX as u32 {
            if let Some(character) = char::from_u32(number) {
                assert_eq!(
                    whitespace
                        .iter()
                        .any(|(start, end)| (*start..=*end).contains(&number)),
                    character.is_whitespace(),
                    "U+{number:04X}"
                );
            }
        }
    }
}
