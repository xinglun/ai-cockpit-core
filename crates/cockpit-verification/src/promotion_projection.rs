use crate::parity_inputs::PARITY_PAGES;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

const LANGUAGES: [(&str, &str, &str); 3] = [
    ("", "Implemented", "terminal lifecycle"),
    (".zh-CN", "已实现", "终态 lifecycle"),
    (".ja", "Implemented", "terminal lifecycle"),
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectionReferences {
    work_item_id: String,
    archive: String,
    verification: String,
    finalization: Option<String>,
    close: String,
    recovery: Option<String>,
}

pub fn bounded_status_projection(work_item_id: &str, scope: &Value) -> bool {
    let Some(paths) = scope.as_array() else {
        return false;
    };
    if !paths.iter().all(|path| {
        path.as_str().is_some_and(|path| {
            !path.is_empty()
                && !path.starts_with(['/', '\\'])
                && !path.contains('*')
                && !Path::new(path)
                    .components()
                    .any(|part| part == Component::ParentDir)
                && (PARITY_PAGES.contains(&path)
                    || (path.starts_with("docs/work-items/") && path.ends_with(".md")))
        })
    }) {
        return false;
    }
    let includes = |required: &str| paths.iter().any(|entry| entry.as_str() == Some(required));
    PARITY_PAGES.into_iter().all(includes)
        && LANGUAGES
            .into_iter()
            .all(|(suffix, _, _)| includes(&format!("docs/work-items/{work_item_id}{suffix}.md")))
}

fn line_boundary(character: char) -> bool {
    matches!(
        character,
        '\n' | '\r'
            | '\u{b}'
            | '\u{c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

fn whitespace(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\u{1c}'..='\u{1f}')
}

pub fn is_promotion_work_item_id(id: &str) -> bool {
    let Some((number, name)) = id.strip_prefix("WI-").and_then(|body| body.split_once('-')) else {
        return false;
    };
    let digits = number.bytes().take_while(u8::is_ascii_digit).count();
    let suffix = &number.as_bytes()[digits..];
    digits > 0
        && (suffix.is_empty() || matches!(suffix, [letter] if letter.is_ascii_alphabetic()))
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn frontmatter(text: &str, references: &ProjectionReferences) -> Result<String, String> {
    let body = text
        .strip_prefix("---\n")
        .ok_or("Work Item document frontmatter is missing")?;
    let end = body
        .find("\n---\n")
        .ok_or("Work Item document frontmatter is malformed")?;
    let mut terminal_fields = [
        ("terminalArchive", Some(references.archive.as_str()), 0),
        (
            "terminalVerification",
            Some(references.verification.as_str()),
            0,
        ),
        (
            "terminalFinalization",
            references.finalization.as_deref(),
            0,
        ),
        ("terminalDecision", Some(references.close.as_str()), 0),
    ];
    let mut status_count = 0;
    let mut verifier_count = 0;
    let mut retained = Vec::new();
    let mut insertion = None;
    for line in body[..end].split_inclusive(line_boundary) {
        let line = line.trim_end_matches(line_boundary);
        let key = line.split_once(':').map(|(key, _)| key);
        match key {
            Some("status") => {
                status_count += 1;
                retained.push("status: implemented".into());
            }
            Some("lastVerifiedBy") => {
                verifier_count += 1;
                retained.push(format!("lastVerifiedBy: {}", references.work_item_id));
                insertion = Some(retained.len());
            }
            _ => {
                if let Some((_, _, count)) = terminal_fields
                    .iter_mut()
                    .find(|(field, _, _)| Some(*field) == key)
                {
                    *count += 1;
                } else {
                    retained.push(line.into());
                }
            }
        }
    }
    if status_count != 1 {
        return Err("frontmatter status must appear exactly once".into());
    }
    if verifier_count != 1 {
        return Err("frontmatter lastVerifiedBy must appear exactly once".into());
    }
    if terminal_fields.iter().any(|(_, _, count)| *count > 1) {
        return Err("terminal frontmatter field is duplicated".into());
    }
    let insertion = insertion.ok_or("frontmatter terminal insertion point is missing")?;
    retained.splice(
        insertion..insertion,
        terminal_fields
            .into_iter()
            .filter_map(|(field, value, _)| value.map(|value| format!("{field}: {value}"))),
    );
    Ok(format!("---\n{}{}", retained.join("\n"), &body[end..]))
}

fn row_matches(line: &str, id: &str) -> bool {
    let Some(row) = line.strip_prefix('|') else {
        return false;
    };
    let mut characters = row.trim_start_matches(whitespace).chars();
    let matches = id.chars().all(|expected| {
        characters.next().is_some_and(|character| {
            let folded = match character {
                'İ' | 'ı' => 'i',
                'ſ' => 's',
                'K' => 'k',
                character => character.to_ascii_lowercase(),
            };
            folded == expected.to_ascii_lowercase()
        })
    });
    matches
        && characters
            .next()
            .is_some_and(|next| whitespace(next) || matches!(next, '—' | '|'))
}

fn parity_row(lines: &[&str], id: &str, short: &str) -> Result<usize, String> {
    let matching = |id| {
        lines
            .iter()
            .enumerate()
            .filter(move |(_, line)| row_matches(line.trim_end_matches('\n'), id))
            .map(|(index, _)| index)
    };
    let mut full = matching(id);
    let first_match = if let Some(index) = full.next() {
        full.next().is_none().then_some(index)
    } else {
        let mut fallback = matching(short);
        fallback.next().filter(|_| fallback.next().is_none())
    };
    first_match.ok_or_else(|| format!("expected exactly one parity row for {short}"))
}

fn parity(
    text: &str,
    suffix: &str,
    status: &str,
    label: &str,
    references: &ProjectionReferences,
) -> Result<String, String> {
    let id = &references.work_item_id;
    let short = id.splitn(3, '-').take(2).collect::<Vec<_>>().join("-");
    let lines: Vec<_> = text.split_inclusive(line_boundary).collect();
    let index = parity_row(&lines, id, &short)?;
    let row = lines[index];
    let cells: Vec<_> = row
        .trim_end_matches('\n')
        .split_once('|')
        .and_then(|(_, rest)| rest.rsplit_once('|'))
        .map_or_else(Vec::new, |(fields, _)| {
            fields
                .split('|')
                .map(|field| field.trim_matches(whitespace))
                .collect()
        });
    let [name, current_status, _, ..] = cells.as_slice() else {
        return Err(format!("parity row for {short} is malformed"));
    };
    let link = format!("[Work Item](../work-items/{id}{suffix}.md)");
    let archive = format!("`{}`", references.archive);
    let verification = format!("`{}`", references.verification);
    let close = format!("`{}`", references.close);
    let finalization = references
        .finalization
        .as_ref()
        .map(|path| format!("`{path}`"));
    if current_status.to_lowercase().contains("recovered") || current_status.contains("已恢复") {
        if [link.as_str(), &archive, &verification, &close]
            .into_iter()
            .chain(finalization.as_deref())
            .all(|reference| row.contains(reference))
        {
            return Ok(text.into());
        }
        return Err("mixed recovery/retry parity row is missing retry evidence".into());
    }
    let mut evidence = vec![
        link,
        format!("{label}: archive {archive}"),
        format!("verification {verification}"),
    ];
    if let Some(finalization) = finalization {
        evidence.push(format!("finalization {finalization}"));
    }
    evidence.push(format!("close {close}"));
    if let Some(recovery) = &references.recovery {
        evidence.push(format!("recovery `{recovery}`"));
    }
    let newline = if row.ends_with('\n') { "\n" } else { "" };
    Ok(format!(
        "{}| {name} | {status} | {}. |{newline}{}",
        lines[..index].concat(),
        evidence.join("; "),
        lines[index + 1..].concat()
    ))
}

fn require_regular_file(path: &Path) -> Result<(), String> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return Ok(());
    }
    Err(format!(
        "{}: must be a regular non-symlink file",
        path.display()
    ))
}

fn read_markdown(path: &Path) -> Result<String, String> {
    fs::read_to_string(path)
        .map(|text| crate::text_normalization::normalize_text_line_endings(&text))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn pending_work_item_page(current: &str, expected: &str, id: &str) -> bool {
    const TERMINAL_FIELDS: [&str; 4] = [
        "terminalArchive",
        "terminalVerification",
        "terminalFinalization",
        "terminalDecision",
    ];
    fn fields(header: &str) -> BTreeMap<&str, Vec<&str>> {
        let mut fields = BTreeMap::<_, Vec<_>>::new();
        for line in header.split_inclusive(line_boundary) {
            let line = line.trim_end_matches(line_boundary);
            let key = line.split_once(':').map_or("", |(key, _)| key);
            fields.entry(key).or_default().push(line);
        }
        fields
    }
    let Some((current_header, current_body)) = current
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---\n"))
    else {
        return false;
    };
    let Some((expected_header, expected_body)) = expected
        .strip_prefix("---\n")
        .and_then(|text| text.split_once("\n---\n"))
    else {
        return false;
    };
    let mut current = fields(current_header);
    let mut expected = fields(expected_header);
    for field in TERMINAL_FIELDS {
        if current.contains_key(field) {
            return false;
        }
        expected.remove(field);
    }
    let verifier = format!("lastVerifiedBy: {id}");
    expected.remove("status");
    expected.remove("lastVerifiedBy");
    current.remove("status").as_deref() == Some(&["status: in_progress"])
        && current.remove("lastVerifiedBy").as_deref() == Some(&[verifier.as_str()])
        && current == expected
        && current_body == expected_body
}

fn pending_parity_page(
    current: &str,
    expected: &str,
    suffix: &str,
    references: &ProjectionReferences,
) -> bool {
    let id = &references.work_item_id;
    let short = id.splitn(3, '-').take(2).collect::<Vec<_>>().join("-");
    let current: Vec<_> = current.split_inclusive(line_boundary).collect();
    let expected: Vec<_> = expected.split_inclusive(line_boundary).collect();
    let Ok(index) = parity_row(&current, id, &short) else {
        return false;
    };
    if current.len() != expected.len() {
        return false;
    }
    let row = current[index];
    let Some((cells, _)) = row
        .trim_end_matches('\n')
        .split_once('|')
        .and_then(|(_, rest)| rest.rsplit_once('|'))
    else {
        return false;
    };
    let mut fields = cells.split('|');
    let status = match suffix {
        ".zh-CN" => "进行中 → 验证关闭后已实现",
        ".ja" => "In progress → verified close 後 Implemented",
        _ => "In progress → Implemented after verified close",
    };
    if fields.nth(1).map(|cell| cell.trim_matches(whitespace)) != Some(status)
        || fields.next().is_none()
    {
        return false;
    }
    let required = [
        format!("[Work Item](../work-items/{id}{suffix}.md)"),
        format!("archive `.ai/work-items/archive/{id}.contract.json`"),
        format!("verification `.ai/evidence/{id}.verification.json`"),
        format!("close `.ai/decisions/{id}.close.json`"),
    ];
    required.iter().all(|value| row.contains(value))
        && (references.finalization.is_none()
            || row.contains(&format!("finalization `.ai/decisions/{id}.finalize.json`")))
        && current[..index] == expected[..index]
        && current[index + 1..] == expected[index + 1..]
}

#[derive(Serialize)]
pub struct ProjectionDocument {
    pub current: String,
    pub expected: String,
    pub pending_matches: bool,
}

pub fn projection_documents(
    root: &Path,
    references: &ProjectionReferences,
) -> Result<BTreeMap<String, ProjectionDocument>, String> {
    if !is_promotion_work_item_id(&references.work_item_id) {
        return Err("invalid promotion Work Item ID".into());
    }
    let mut changes = BTreeMap::new();
    for (suffix, status, label) in LANGUAGES {
        let item = format!("docs/work-items/{}{suffix}.md", references.work_item_id);
        let ledger = format!("docs/reference/reference-parity{suffix}.md");
        let item_path = root.join(&item);
        let ledger_path = root.join(&ledger);
        require_regular_file(&item_path)?;
        require_regular_file(&ledger_path)?;
        let current = read_markdown(&item_path)?;
        let expected = frontmatter(&current, references)?;
        let pending_matches = pending_work_item_page(&current, &expected, &references.work_item_id);
        changes.insert(
            item,
            ProjectionDocument {
                current,
                expected,
                pending_matches,
            },
        );

        let current = read_markdown(&ledger_path)?;
        let expected = parity(&current, suffix, status, label, references)?;
        let pending_matches = pending_parity_page(&current, &expected, suffix, references);
        changes.insert(
            ledger,
            ProjectionDocument {
                current,
                expected,
                pending_matches,
            },
        );
    }
    Ok(changes)
}

pub fn planned_changes(
    root: &Path,
    references: &ProjectionReferences,
) -> Result<BTreeMap<String, String>, String> {
    Ok(projection_documents(root, references)?
        .into_iter()
        .map(|(path, document)| (path, document.expected))
        .collect())
}
