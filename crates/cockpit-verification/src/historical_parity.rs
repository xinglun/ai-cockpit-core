use serde::Deserialize;
use std::{
    collections::HashSet,
    path::{Component, Path},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoricalParityPolicy {
    locales: Locales,
    table_divider: String,
    required_references: Vec<String>,
    active_reference: String,
    invalid_scope_markers: Vec<String>,
    work_item_document_directory: String,
    historical_link_prefix: String,
    live_contract_directories: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Locales {
    en: Locale,
    #[serde(rename = "zh-CN")]
    zh_cn: Locale,
    ja: Locale,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Locale {
    omission: String,
    header: String,
    active: Vec<String>,
    terminal: String,
}

impl HistoricalParityPolicy {
    pub fn built_in() -> Result<Self, serde_json::Error> {
        serde_json::from_str(include_str!("historical_parity_policy.json"))
    }

    fn locale(&self, document: &Path) -> &Locale {
        let name = document
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if name.ends_with(".zh-CN.md") {
            &self.locales.zh_cn
        } else if name.ends_with(".ja.md") {
            &self.locales.ja
        } else {
            &self.locales.en
        }
    }

    pub fn mentions_omission_heading(&self, document: &Path, text: &str) -> bool {
        self.locale(document)
            .omission
            .lines()
            .next()
            .is_some_and(|heading| text.contains(heading))
    }

    pub fn pending_work_item_row(&self, document: &Path, id: &str) -> Option<(String, String)> {
        if !work_item_id_is_valid(id) {
            return None;
        }
        let locale = self.locale(document);
        let references = self
            .required_references
            .iter()
            .chain(std::iter::once(&self.active_reference))
            .map(|reference| format!("\x60{}\x60", reference.replace("{workItemId}", id)))
            .collect::<Vec<_>>()
            .join(", ");
        let status = locale.active.first()?;
        let table = format!("{}\n{}\n", locale.header, self.table_divider);
        Some((table, format!("| {id} | {status} | {references} |")))
    }

    pub fn is_omission(&self, document: &Path, text: &str) -> bool {
        let locale = self.locale(document);
        let normalized = text.contains("\r\n").then(|| text.replace("\r\n", "\n"));
        let text = normalized.as_deref().unwrap_or(text).trim();
        let text = text
            .strip_prefix("---\n")
            .and_then(|document| document.split_once("\n---\n"))
            .filter(|(head, _)| head.lines().any(|line| line == "status: retired"))
            .map_or(text, |(_, body)| body.trim());
        if text == locale.omission {
            return true;
        }
        let prefix = format!(
            "{}\n\n{}\n{}\n",
            locale.omission, locale.header, self.table_divider
        );
        let Some(rows) = text.strip_prefix(&prefix) else {
            return false;
        };
        let mut seen = HashSet::new();
        let mut rows = rows.split_terminator([
            '\n', '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
            '\u{2029}',
        ]);
        rows.all(|row| {
            let Some((id, rest)) = row.strip_prefix("| ").and_then(|row| row.split_once(" | "))
            else {
                return false;
            };
            let Some((status, scope)) = rest.split_once(" | ") else {
                return false;
            };
            let Some(scope) = scope.strip_suffix(" |") else {
                return false;
            };
            let active = locale.active.iter().any(|label| label == status);
            let contains_reference = |pattern: &str| {
                scope.contains(&format!("`{}`", pattern.replace("{workItemId}", id)))
            };
            work_item_id_is_valid(id)
                && seen.insert(id)
                && (active || status == locale.terminal)
                && !scope.contains('|')
                && !scope
                    .split(|character: char| !character.is_ascii_alphanumeric() && character != '-')
                    .any(|token| work_item_id_is_valid(token) && token != id)
                && self
                    .required_references
                    .iter()
                    .all(|reference| contains_reference(reference))
                && (!active || contains_reference(&self.active_reference))
                && !self
                    .invalid_scope_markers
                    .iter()
                    .any(|marker| scope.contains(marker))
        }) && !seen.is_empty()
    }

    pub fn is_retired_evidence_link(
        &self,
        repository: &Path,
        document: &Path,
        target: &str,
    ) -> bool {
        if !document.starts_with(&self.work_item_document_directory) {
            return false;
        }
        let Some(name) = document
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".md"))
        else {
            return false;
        };
        let id = name
            .strip_suffix(".zh-CN")
            .or_else(|| name.strip_suffix(".ja"))
            .unwrap_or(name);
        let Ok(target) = Path::new(target).strip_prefix(&self.historical_link_prefix) else {
            return false;
        };
        work_item_id_is_valid(id)
            && !target.components().any(|part| part == Component::ParentDir)
            && target.iter().any(|part| {
                part.to_str().is_some_and(|part| {
                    part == id
                        || part
                            .strip_prefix(id)
                            .is_some_and(|rest| rest.starts_with('.'))
                })
            })
            && self.live_contract_directories.iter().all(|dir| {
                let path = repository.join(dir).join(format!("{id}.contract.json"));
                !path.exists() && !path.is_symlink()
            })
    }
}

fn work_item_id_is_valid(value: &str) -> bool {
    let Some(value) = value.strip_prefix("WI-") else {
        return false;
    };
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    let suffix = &value[digits..];
    suffix.is_empty()
        || suffix.strip_prefix('-').is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}
