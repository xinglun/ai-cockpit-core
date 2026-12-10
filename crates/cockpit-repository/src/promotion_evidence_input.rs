use super::{legacy_closeout_source::read_regular_cap_bounded, reject_duplicate_json_keys};
use cap_std::{ambient_authority, fs::Dir};
use cockpit_core::Digest;
use cockpit_verification::promotion_projection::is_promotion_work_item_id;
use serde::Serialize;
use serde_json::{Map, Value};
use std::{fs, io::ErrorKind, path::Path};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionEvidenceInput {
    pub(super) repository_id: String,
    pub(super) base_revision: String,
    pub(super) contract_path: String,
    pub(super) contract_digest: Digest,
    pub(super) contract_json: String,
    pub(super) evidence_path: String,
    pub(super) close_path: String,
    pub(super) close_json: String,
}

struct EvidenceObject {
    fields: Map<String, Value>,
    json: String,
}

pub(super) fn python_non_finite_constants_as_zero(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut cursor = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut replaced = false;
    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if in_string {
            output.push(byte);
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            cursor += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            output.push(byte);
            cursor += 1;
            continue;
        }
        let token = [b"-Infinity".as_slice(), b"Infinity", b"NaN"]
            .into_iter()
            .find(|token| {
                let end = cursor + token.len();
                let before = cursor == 0
                    || bytes.get(cursor - 1).is_some_and(|previous| {
                        matches!(previous, b' ' | b'\t' | b'\n' | b'\r' | b':' | b',' | b'[')
                    });
                let after = end == bytes.len()
                    || bytes.get(end).is_some_and(|next| {
                        matches!(next, b' ' | b'\t' | b'\n' | b'\r' | b',' | b']' | b'}')
                    });
                before && after && bytes.get(cursor..end) == Some(*token)
            });
        if let Some(token) = token {
            output.push(b'0');
            cursor += token.len();
            replaced = true;
        } else {
            output.push(byte);
            cursor += 1;
        }
    }
    if replaced {
        String::from_utf8(output).ok()
    } else {
        None
    }
}

pub(super) fn read_promotion_source(root: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let path = root.join(relative);
    let file_required = || format!("{}: must be a regular non-symlink file", path.display());
    let malformed = |reason: &str| format!("{}: malformed JSON: {reason}", path.display());
    if !fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
        return Err(file_required());
    }
    let parent = path.parent().ok_or_else(file_required)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(file_required)?;
    let directory = Dir::open_ambient_dir(parent, ambient_authority())
        .map_err(|error| malformed(&error.to_string()))?;
    read_regular_cap_bounded(&directory, name, &path, u64::MAX)
        .map_err(|error| malformed(&error.to_string()))
}

fn read_object(root: &Path, relative: &str) -> Result<EvidenceObject, String> {
    let path = root.join(relative);
    let malformed = |reason: &str| format!("{}: malformed JSON: {reason}", path.display());
    let bytes = read_promotion_source(root, relative)?;
    let json = String::from_utf8(bytes).map_err(|error| malformed(&error.to_string()))?;
    let mut normalized = None;
    if relative == ".ai/project.json" {
        normalized = python_non_finite_constants_as_zero(&json);
    }
    let parse_text = normalized.as_deref().unwrap_or(&json);
    reject_duplicate_json_keys(parse_text.as_bytes()).map_err(|error| malformed(&error))?;
    let value = serde_json::from_str(parse_text).map_err(|error| malformed(&error.to_string()))?;
    let Value::Object(fields) = value else {
        return Err(malformed("top level must be an object"));
    };
    Ok(EvidenceObject { fields, json })
}

pub(super) fn read_promotion_json(root: &Path, relative: &str) -> Result<Value, String> {
    read_object(root, relative).map(|object| Value::Object(object.fields))
}

pub(super) fn require(condition: bool, message: &str) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn required_text<'a>(
    fields: &'a Map<String, Value>,
    field: &str,
    missing: &str,
) -> Result<&'a str, String> {
    fields
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| missing.into())
}

pub fn closed_promotion_candidates(root: &Path) -> Result<Vec<String>, String> {
    let directory = root.join(".ai/decisions");
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(format!("{}: {error}", directory.display())),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
        let name = entry.file_name();
        let matches = if cfg!(windows) {
            let folded = name.to_string_lossy().to_lowercase();
            folded.starts_with("wi-") && folded.ends_with(".close.json")
        } else {
            let bytes = name.as_encoded_bytes();
            bytes.starts_with(b"WI-") && bytes.ends_with(b".close.json")
        };
        if matches {
            paths.push(entry.path());
        }
    }
    if cfg!(windows) {
        paths.sort_by_cached_key(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
        });
    } else {
        paths.sort_unstable();
    }
    let mut candidates = Vec::new();
    for path in paths {
        if !fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            return Err(format!(
                "{}: must be a regular non-symlink file",
                path.display()
            ));
        }
        if let Some(id) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".close.json"))
            .filter(|id| is_promotion_work_item_id(id))
        {
            candidates.push(id.to_owned());
        }
    }
    Ok(candidates)
}

pub fn read_promotion_evidence_input(
    root: &Path,
    work_item_id: &str,
) -> Result<PromotionEvidenceInput, String> {
    require(
        is_promotion_work_item_id(work_item_id),
        &format!("invalid Work Item ID: {work_item_id}"),
    )?;
    let project = read_object(root, ".ai/project.json")?;
    let repository_id = required_text(
        &project.fields,
        "repositoryId",
        "repository identity is missing",
    )?;
    let archive_path = format!(".ai/work-items/archive/{work_item_id}.archive.json");
    let contract_path = format!(".ai/work-items/archive/{work_item_id}.contract.json");
    let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
    let close_path = format!(".ai/decisions/{work_item_id}.close.json");
    let archive = read_object(root, &archive_path)?.fields;
    let contract = read_object(root, &contract_path)?;
    let evidence = read_object(root, &evidence_path)?.fields;
    let close = read_object(root, &close_path)?;

    let text = |object: &Map<String, Value>, key, expected: &str| {
        object.get(key).and_then(Value::as_str) == Some(expected)
    };
    let passing =
        |object: &Map<String, Value>| object.get("passed").and_then(Value::as_bool) == Some(true);
    require(
        text(&archive, "state", "archived") && text(&archive, "workItemId", work_item_id),
        "archive identity or state mismatch",
    )?;
    require(
        text(&contract.fields, "workItemId", work_item_id),
        "archived Contract Work Item identity mismatch",
    )?;
    require(
        text(&contract.fields, "repositoryId", repository_id),
        "repository identity mismatch in archived Contract",
    )?;
    let base_revision = required_text(
        &contract.fields,
        "baseRevision",
        "archived Contract base is missing",
    )?;
    let archive_files = archive
        .get("files")
        .and_then(Value::as_object)
        .ok_or("archive file manifest is missing")?;
    require(
        text(archive_files, "contractPath", &contract_path),
        "archive Contract path mismatch",
    )?;
    let contract_digest = Digest::sha256_bytes(contract.json.as_bytes());
    require(
        text(
            archive_files,
            "contractDigest",
            &contract_digest.to_string(),
        ),
        "archive Contract digest mismatch",
    )?;

    require(
        text(&evidence, "workItemId", work_item_id),
        "verification Work Item identity mismatch",
    )?;
    require(
        text(&evidence, "repositoryId", repository_id),
        "verification repository identity mismatch",
    )?;
    require(passing(&evidence), "verification evidence is not passing")?;
    let receipt = evidence
        .get("receipt")
        .and_then(Value::as_object)
        .ok_or("verification receipt is missing")?;
    require(
        text(receipt, "workItemId", work_item_id)
            && text(receipt, "repositoryId", repository_id)
            && passing(receipt),
        "verification receipt identity or result mismatch",
    )?;

    Ok(PromotionEvidenceInput {
        repository_id: repository_id.into(),
        base_revision: base_revision.into(),
        contract_path,
        contract_digest,
        contract_json: contract.json,
        evidence_path,
        close_path,
        close_json: close.json,
    })
}
