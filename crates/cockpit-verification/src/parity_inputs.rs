use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

pub const PARITY_PAGES: [&str; 3] = [
    "docs/reference/reference-parity.md",
    "docs/reference/reference-parity.zh-CN.md",
    "docs/reference/reference-parity.ja.md",
];

fn parity_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split([
        '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
        '\u{2029}',
    ])
}

fn table_cells(line: &str) -> Option<impl Iterator<Item = &str>> {
    let (_, table) = line.split_once('|')?;
    let (inner, _) = table.rsplit_once('|')?;
    Some(inner.split('|').map(|cell| {
        cell.trim_matches(|c: char| matches!(c, '\u{1c}'..='\u{1f}') || c.is_whitespace())
    }))
}

pub fn cells(text: &str) -> Vec<Vec<&str>> {
    parity_lines(text)
        .filter_map(|line| table_cells(line).map(Iterator::collect))
        .collect()
}

#[derive(Default)]
pub struct StrictStatusFrontmatter {
    pub work_item_id: Option<String>,
    pub status: Option<String>,
    pub last_verified_by: Option<String>,
}

pub fn strict_status_frontmatter(text: &str) -> Option<StrictStatusFrontmatter> {
    let text = normalize_document_newlines(text);
    let (header, _) = text.strip_prefix("---\n")?.split_once("\n---\n")?;
    let mut fields = StrictStatusFrontmatter::default();
    for line in header.lines() {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            let field = match key {
                "workItemId" => &mut fields.work_item_id,
                "status" => &mut fields.status,
                "lastVerifiedBy" => &mut fields.last_verified_by,
                _ => continue,
            };
            *field = Some(value.trim().to_owned());
        }
    }
    Some(fields)
}

fn normalize_document_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn status_frontmatter(text: &str) -> Option<BTreeMap<String, String>> {
    let text = normalize_document_newlines(text);
    let body = text.strip_prefix("---\n")?;
    let (header, _) = body.split_once("---\n")?;
    let whitespace = |c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}');
    let mut fields = BTreeMap::new();
    for line in header.split([
        '\n', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        if !line.starts_with(whitespace)
            && let Some((key, value)) = line.split_once(':')
        {
            fields.insert(key.to_owned(), value.trim_matches(whitespace).to_owned());
        }
    }
    Some(fields)
}

fn page(root: &Path, relative: &str) -> Result<Option<String>, String> {
    let path = root.join(relative);
    let diagnostic = |error: io::Error| format!("{}: {error}", path.display());
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {
            fs::read_to_string(&path).map(Some).map_err(diagnostic)
        }
        Ok(_) => Ok(None),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(diagnostic(error)),
    }
}

pub fn inputs(root: &Path) -> Result<Value, String> {
    let mut pages = serde_json::Map::new();
    for relative in PARITY_PAGES {
        let rows = match page(root, relative)? {
            Some(text) => serde_json::to_value(cells(&text)).map_err(|error| error.to_string())?,
            None => Value::Null,
        };
        pages.insert(relative.into(), rows);
    }
    Ok(Value::Object(pages))
}

fn registration_token(token: &str) -> bool {
    let Some(body) = token.strip_prefix("WI-") else {
        return false;
    };
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    let remainder = &body.as_bytes()[digits..];
    let suffix = match remainder {
        [letter, suffix @ ..] if letter.is_ascii_alphabetic() => suffix,
        _ => remainder,
    };
    match suffix {
        [] => true,
        [b'-', first, rest @ ..] if first.is_ascii_alphanumeric() => rest
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-'),
        _ => false,
    }
}

pub fn registration_tokens(root: &Path) -> Result<BTreeSet<String>, String> {
    let mut tokens = BTreeSet::new();
    for relative in PARITY_PAGES {
        let Some(text) = page(root, relative)? else {
            continue;
        };
        for row in cells(&text) {
            if let Some(token) = row
                .first()
                .and_then(|first_cell| {
                    first_cell
                        .split(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
                        .next()
                })
                .filter(|token| registration_token(token))
            {
                tokens.insert(token.to_owned());
            }
        }
    }
    Ok(tokens)
}

const PARITY_STATUS_VOCABULARY: [(&str, &[(&str, &str)]); 3] = [
    (
        "docs/reference/reference-parity.md",
        &[("Implemented", "implemented"), ("Recovered", "recovered")],
    ),
    (
        "docs/reference/reference-parity.zh-CN.md",
        &[("已实现", "implemented"), ("已恢复", "recovered")],
    ),
    (
        "docs/reference/reference-parity.ja.md",
        &[
            ("Implemented", "implemented"),
            ("実装済み", "implemented"),
            ("Recovered", "recovered"),
            ("復旧済み", "recovered"),
        ],
    ),
];

pub type ParityStatuses = BTreeMap<String, Vec<String>>;

fn parity_id_letter(character: char) -> bool {
    character.is_ascii_alphabetic() || matches!(character, 'İ' | 'ı' | 'ſ' | 'K')
}

pub fn work_item_id_from_cell(cell: &str) -> Option<String> {
    let token = cell
        .split(|character: char| {
            character.is_whitespace() || matches!(character, '\u{1c}'..='\u{1f}' | '—' | '|')
        })
        .next()?;
    let mut characters = token.chars();
    if !matches!(characters.next(), Some('W' | 'w'))
        || !matches!(characters.next(), Some('I' | 'i' | 'İ' | 'ı'))
        || characters.next() != Some('-')
    {
        return None;
    }
    let body = characters.as_str();
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let suffix = &body[digits..];
    let remainder = suffix.strip_prefix(parity_id_letter).unwrap_or(suffix);
    if remainder.is_empty() {
        return Some(token.to_uppercase());
    }
    let mut name = remainder.strip_prefix('-')?.chars();
    let first = name.next()?;
    if !(first.is_ascii_digit() || parity_id_letter(first))
        || !name.all(|character| {
            character.is_ascii_digit() || parity_id_letter(character) || character == '-'
        })
    {
        return None;
    }
    let full_id_keeps_case = token.starts_with("WI-")
        && (suffix == remainder
            || suffix.starts_with(|character: char| character.is_ascii_alphabetic()))
        && first.is_ascii_alphanumeric();
    Some(if full_id_keeps_case {
        token.to_owned()
    } else {
        token.to_uppercase()
    })
}

const PENDING_DOCUMENTS: [(&str, &str); 3] = [
    (PARITY_PAGES[0], "In progress"),
    (PARITY_PAGES[1], "进行中"),
    (PARITY_PAGES[2], "In progress"),
];

#[derive(Debug, thiserror::Error)]
pub enum PendingParityRowError {
    #[error("expected parity rows")]
    MissingRows,
    #[error("expected three parity rows")]
    WrongCount,
    #[error("expected parity row text")]
    MissingText,
    #[error("pending parity row differs from its canonical record references: {0}")]
    InvalidReferences(&'static str),
}

pub fn pending_parity_rows(
    value: &serde_json::Value,
) -> Result<
    impl Iterator<Item = (&serde_json::Value, (&'static str, &'static str))>,
    PendingParityRowError,
> {
    let rows = value.as_array().ok_or(PendingParityRowError::MissingRows)?;
    if rows.len() != PENDING_DOCUMENTS.len() {
        return Err(PendingParityRowError::WrongCount);
    }
    Ok(rows.iter().zip(PENDING_DOCUMENTS))
}

pub fn validate_pending_parity_row(
    row: &serde_json::Value,
    id: &str,
    short: &str,
    (relative, status): (&'static str, &'static str),
) -> Result<(), PendingParityRowError> {
    let text = row["row"]
        .as_str()
        .ok_or(PendingParityRowError::MissingText)?;
    let identifies_work_item = text
        .strip_prefix("| ")
        .and_then(|row| row.split_once(' '))
        .is_some_and(|(token, _)| token == id || token == short);
    if row.as_object().is_some_and(|fields| fields.len() == 2)
        && row["path"].as_str() == Some(relative)
        && identifies_work_item
        && text.contains(&format!("| {status} |"))
        && text.contains(&format!(".ai/evidence/{id}.verification.json"))
        && text.contains(&format!(".ai/decisions/{id}.finalize.json"))
    {
        Ok(())
    } else {
        Err(PendingParityRowError::InvalidReferences(relative))
    }
}

fn short_work_item_id_parts(work_item_id: &str) -> Option<(&str, &str)> {
    let mut characters = work_item_id.chars();
    if !matches!(characters.next(), Some('W' | 'w'))
        || !matches!(characters.next(), Some('I' | 'i' | 'İ' | 'ı'))
        || characters.next() != Some('-')
    {
        return None;
    }
    let rest = characters.as_str();
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let suffix = &rest[digits..];
    let remainder = suffix.strip_prefix(parity_id_letter).unwrap_or(suffix);
    Some(work_item_id.split_at(work_item_id.len() - remainder.len()))
}

pub fn governance_short_work_item_id(work_item_id: &str) -> Option<String> {
    let (prefix, _) = short_work_item_id_parts(work_item_id)?;
    Some(prefix.to_uppercase())
}

pub fn status_short_work_item_id(work_item_id: &str) -> Option<String> {
    let (prefix, remainder) = short_work_item_id_parts(work_item_id)?;
    if !remainder.is_empty() && !remainder.starts_with('-') {
        return None;
    }
    let (_, number) = prefix.split_once('-')?;
    Some(format!("WI-{}", number.to_uppercase()))
}

pub fn governance_status_cell(line: &str) -> Option<&str> {
    let status = line
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
        .trim_matches('|')
        .split('|')
        .nth(1)?
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'));
    (!status.is_empty()).then_some(status)
}

type GovernanceRows = BTreeMap<String, BTreeMap<&'static str, String>>;

fn missing_governance_page(error: &io::Error) -> bool {
    #[cfg(unix)]
    let unavailable_descriptor = matches!(error.raw_os_error(), Some(libc::ELOOP | libc::EBADF));
    #[cfg(not(unix))]
    let unavailable_descriptor = false;
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    ) || unavailable_descriptor
}

pub fn governance_rows(root: &Path) -> Result<(GovernanceRows, Vec<&'static str>), String> {
    let mut rows = GovernanceRows::new();
    let mut missing = Vec::new();
    for relative in PARITY_PAGES {
        let path = root.join(relative);
        let diagnostic = |error: io::Error| format!("{}: {error}", path.display());
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => {
                missing.push(relative);
                continue;
            }
            Err(error) if missing_governance_page(&error) => {
                missing.push(relative);
                continue;
            }
            Err(error) => return Err(diagnostic(error)),
        }
        let text = fs::read_to_string(&path).map_err(diagnostic)?;
        for line in parity_lines(&text) {
            let work_item = table_cells(line)
                .and_then(|mut cells| cells.next())
                .and_then(work_item_id_from_cell);
            if let Some(work_item) = work_item {
                rows.entry(work_item)
                    .or_default()
                    .insert(relative, line.to_owned());
            }
        }
    }
    Ok((rows, missing))
}

pub fn status_rows(root: &Path) -> Result<(ParityStatuses, Vec<String>), String> {
    let mut rows = BTreeMap::<String, Vec<String>>::new();
    let mut errors = Vec::new();
    for (relative, vocabulary) in PARITY_STATUS_VOCABULARY {
        let Some(page_text) = page(root, relative)? else {
            errors.push(format!(
                "{relative}: parity document must be a regular file"
            ));
            continue;
        };
        let mut seen = BTreeSet::new();
        for cells in cells(&page_text) {
            let [first, text, ..] = cells.as_slice() else {
                continue;
            };
            let Some(work_item_id) = work_item_id_from_cell(first) else {
                continue;
            };
            let state = vocabulary
                .iter()
                .find_map(|(label, state)| (*text == *label).then_some(*state))
                .or_else(|| {
                    let has_implemented = vocabulary
                        .iter()
                        .any(|(label, state)| *state == "implemented" && text.contains(label));
                    let has_recovered = vocabulary
                        .iter()
                        .any(|(label, state)| *state == "recovered" && text.contains(label));
                    (has_implemented && has_recovered).then_some("mixed")
                })
                .or_else(|| {
                    let lower = text.to_lowercase();
                    (text.contains('→')
                        && ["close", "关闭", "verified close 後", "検証済みクローズ後"]
                            .iter()
                            .any(|marker| lower.contains(marker)))
                    .then_some("conditional")
                });
            let Some(state) = state else {
                continue;
            };
            if !seen.insert(work_item_id.clone()) {
                errors.push(format!(
                    "{relative}: duplicate parity row for {work_item_id}"
                ));
                continue;
            }
            rows.entry(work_item_id).or_default().push(state.to_owned());
        }
    }
    Ok((rows, errors))
}

#[cfg(test)]
mod strict_status_tests {
    use super::*;

    #[test]
    fn strict_metadata_preserves_delimiters_and_top_level_fields() {
        let triple = "---\r\nworkItemId: WI-1\r\n status: ignored\r\nstatus: historical\r\nlastVerifiedBy: WI-2\r\n---\r\n";
        let fields = strict_status_frontmatter(triple).unwrap();
        assert_eq!(fields.work_item_id.as_deref(), Some("WI-1"));
        assert_eq!(fields.status.as_deref(), Some("historical"));
        assert_eq!(fields.last_verified_by.as_deref(), Some("WI-2"));
        let inline_delimiter = "---\nstatus: historical---\n";
        assert!(strict_status_frontmatter(inline_delimiter).is_none());
        assert!(status_frontmatter(inline_delimiter).is_some());
    }
}
