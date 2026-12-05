use std::{fmt, ops::Range};

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use syn::{Meta, Token, parse::Parser, punctuated::Punctuated};

#[derive(Debug, Eq, PartialEq)]
pub enum CommentScanError {
    LexicalAnalysisUnavailable,
    TokenLocationsUnavailable,
    NestingLimit,
}

impl fmt::Display for CommentScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LexicalAnalysisUnavailable => f.write_str("Rust lexical analysis failed"),
            Self::TokenLocationsUnavailable => f.write_str("Rust token locations are unavailable"),
            Self::NestingLimit => f.write_str("Rust token nesting exceeds the scan limit"),
        }
    }
}

impl std::error::Error for CommentScanError {}

pub fn rust_source_comment_and_doc_ranges(
    source: &str,
) -> Result<Vec<Range<usize>>, CommentScanError> {
    let after_bom = source.strip_prefix('\u{feff}').unwrap_or(source);
    let after_bom = if after_bom.starts_with("#!") {
        let parsed =
            syn::parse_file(after_bom).map_err(|_| CommentScanError::LexicalAnalysisUnavailable)?;
        if let Some(shebang) = parsed.shebang {
            &after_bom[shebang.len()..]
        } else {
            after_bom
        }
    } else {
        after_bom
    };
    let offset = source.len() - after_bom.len();
    let tokens = after_bom
        .parse::<TokenStream>()
        .map_err(|_| CommentScanError::LexicalAnalysisUnavailable)?;
    let mut covered = vec![false; after_bom.len()];
    let mut comments = Vec::new();
    cover_tokens(after_bom, tokens, &mut covered, &mut comments, offset, 0)?;
    let mut cursor = 0;
    while cursor < after_bom.len() {
        if covered[cursor] {
            cursor += 1;
            continue;
        }
        let start = cursor;
        let tail = &after_bom.as_bytes()[cursor..];
        if tail.starts_with(b"//") {
            cursor += tail
                .iter()
                .position(|byte| *byte == b'\n')
                .unwrap_or(tail.len());
        } else if tail.starts_with(b"/*") {
            cursor = block_comment_end(after_bom.as_bytes(), cursor)?;
        } else {
            let whitespace = after_bom[cursor..].chars().next().unwrap();
            if !matches!(
                whitespace,
                '\t'..='\r' | ' ' | '\u{0085}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}'
            ) {
                return Err(CommentScanError::TokenLocationsUnavailable);
            }
            cursor += whitespace.len_utf8();
            continue;
        }
        if covered[start..cursor].iter().any(|covered| *covered) {
            return Err(CommentScanError::TokenLocationsUnavailable);
        }
        comments.push(start + offset..cursor + offset);
    }
    comments.sort_by_key(|span| span.start);
    Ok(comments)
}

fn cover_tokens(
    source: &str,
    tokens: TokenStream,
    covered: &mut [bool],
    docs: &mut Vec<Range<usize>>,
    offset: usize,
    depth: usize,
) -> Result<(), CommentScanError> {
    if depth > 128 {
        return Err(CommentScanError::NestingLimit);
    }
    let mut prefix = AttributePrefix::None;
    for token in tokens {
        let span = token.span().byte_range();
        let text = source
            .get(span.clone())
            .filter(|text| !text.is_empty())
            .ok_or(CommentScanError::TokenLocationsUnavailable)?;
        if text.starts_with("//") || text.starts_with("/*") {
            prefix = AttributePrefix::None;
            continue;
        }
        prefix = match (&token, prefix) {
            (TokenTree::Punct(punct), _) if punct.as_char() == '#' => {
                AttributePrefix::Pound(span.start)
            }
            (TokenTree::Punct(punct), AttributePrefix::Pound(start)) if punct.as_char() == '!' => {
                AttributePrefix::Inner(start)
            }
            (
                TokenTree::Group(group),
                AttributePrefix::Pound(start) | AttributePrefix::Inner(start),
            ) => {
                if is_doc_text_attribute(group, depth)? {
                    docs.push(start + offset..span.end + offset);
                }
                AttributePrefix::None
            }
            _ => AttributePrefix::None,
        };
        match token {
            TokenTree::Group(group) => {
                for delimiter in [group.span_open(), group.span_close()] {
                    let location = delimiter.byte_range();
                    if !matches!(
                        source.get(location.clone()),
                        Some("(" | ")" | "[" | "]" | "{" | "}")
                    ) {
                        return Err(CommentScanError::TokenLocationsUnavailable);
                    }
                    covered[location].fill(true);
                }
                cover_tokens(source, group.stream(), covered, docs, offset, depth + 1)?;
            }
            _ if text == "(/*ERROR*/)" => {
                covered[span.start] = true;
                covered[span.end - 1] = true;
            }
            _ => covered[span].fill(true),
        }
    }
    Ok(())
}

enum AttributePrefix {
    None,
    Pound(usize),
    Inner(usize),
}

fn is_doc_text_attribute(group: &Group, depth: usize) -> Result<bool, CommentScanError> {
    if group.delimiter() != Delimiter::Bracket {
        return Ok(false);
    }
    let Some(TokenTree::Ident(name)) = group.stream().into_iter().next() else {
        return Ok(false);
    };
    if !matches!(
        name.to_string().as_str(),
        "doc" | "r#doc" | "cfg_attr" | "r#cfg_attr"
    ) {
        return Ok(false);
    }
    let meta =
        syn::parse2(group.stream()).map_err(|_| CommentScanError::LexicalAnalysisUnavailable)?;
    has_doc_text(meta, depth)
}

fn has_doc_text(meta: Meta, depth: usize) -> Result<bool, CommentScanError> {
    if depth > 128 {
        return Err(CommentScanError::NestingLimit);
    }
    let name = meta.path().get_ident().map(ToString::to_string);
    match (name.as_deref(), meta) {
        (Some("doc" | "r#doc"), Meta::NameValue(_)) => Ok(true),
        (Some("cfg_attr" | "r#cfg_attr"), Meta::List(list)) => {
            let arguments = Punctuated::<Meta, Token![,]>::parse_terminated
                .parse2(list.tokens)
                .map_err(|_| CommentScanError::LexicalAnalysisUnavailable)?;
            for attribute in arguments.into_iter().skip(1) {
                if has_doc_text(attribute, depth + 1)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

fn block_comment_end(source: &[u8], start: usize) -> Result<usize, CommentScanError> {
    let mut cursor = start + 2;
    let mut depth = 1;
    while let Some(pair) = source.get(cursor..cursor + 2) {
        match pair {
            b"/*" => {
                depth += 1;
                cursor += 2;
            }
            b"*/" => {
                depth -= 1;
                cursor += 2;
                if depth == 0 {
                    return Ok(cursor);
                }
            }
            _ => cursor += 1,
        }
    }
    Err(CommentScanError::LexicalAnalysisUnavailable)
}
