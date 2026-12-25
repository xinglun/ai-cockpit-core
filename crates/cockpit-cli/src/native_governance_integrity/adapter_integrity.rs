use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path};

enum AdapterInput {
    InvalidRecord(String),
    InvalidTarget(String),
    ManagedTarget {
        path: String,
        text: String,
        expected_digest: Value,
    },
}

pub(crate) fn findings(repository: &Path) -> Result<Vec<Value>> {
    let repository = repository
        .canonicalize()
        .context("resolve adapter integrity repository")?;
    ensure!(
        repository.is_dir(),
        "adapter integrity repository is not a directory"
    );
    let relative_directory = Path::new(".ai").join("adapters");
    let directory = repository.join(&relative_directory);
    match fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(Vec::new()),
        Err(error) if absent_adapter_directory(error.kind()) => return Ok(Vec::new()),
        Err(error) => return Err(error).context("inspect adapter record directory"),
    }
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if absent_adapter_directory(error.kind()) => return Ok(Vec::new()),
        Err(error) => return Err(error).context("list adapter record directory"),
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry.context("read adapter record directory entry")?;
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        let json_record = if cfg!(windows) {
            name_text.to_ascii_lowercase().ends_with(".json")
        } else {
            name_text.ends_with(".json")
        };
        if json_record {
            records.push(relative_directory.join(name));
        }
    }
    records.sort();
    Ok(records
        .iter()
        .filter_map(|record| assess(read_input(&repository, record)))
        .collect())
}

fn absent_adapter_directory(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::PermissionDenied
    )
}

fn read_input(repository: &Path, relative_record: &Path) -> AdapterInput {
    let record_path = relative_record.to_string_lossy().into_owned();
    let record = fs::read(repository.join(relative_record))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let Some(Value::Object(mut record)) = record else {
        return AdapterInput::InvalidRecord(record_path);
    };
    let Some(Value::String(path)) = record.remove("target") else {
        return AdapterInput::InvalidTarget(record_path);
    };
    let Some(text) = read_target(repository, &path) else {
        return AdapterInput::InvalidTarget(path);
    };
    AdapterInput::ManagedTarget {
        path,
        text,
        expected_digest: record.remove("installedDigest").unwrap_or(Value::Null),
    }
}

fn read_target(repository: &Path, relative: &str) -> Option<String> {
    let candidate = Path::new(relative);
    if relative
        .split('/')
        .any(|part| matches!(part, "" | "." | ".."))
        || candidate
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
        || cfg!(windows) && relative.contains('\\')
    {
        return None;
    }
    let path = repository.join(candidate);
    if !fs::symlink_metadata(&path).ok()?.is_file()
        || !path.canonicalize().ok()?.starts_with(repository)
    {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn assess(input: AdapterInput) -> Option<Value> {
    let (path, text, expected_digest) = match input {
        AdapterInput::InvalidRecord(path) => return Some(finding("invalid_adapter_record", &path)),
        AdapterInput::InvalidTarget(path) => return Some(finding("invalid_adapter_target", &path)),
        AdapterInput::ManagedTarget {
            path,
            text,
            expected_digest,
        } => (path, text, expected_digest),
    };
    let normalized = cockpit_verification::text_normalization::normalize_text_line_endings(&text);
    let Ok(Some(section)) = cockpit_agent::managed_section(&normalized, Path::new(&path)) else {
        return Some(finding("invalid_adapter_section", &path));
    };
    let actual = Digest::sha256_bytes(section.as_bytes());
    if expected_digest.as_str() == Some(actual.as_str()) {
        return None;
    }
    let expected = expected_digest
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| legacy_value_text(&expected_digest));
    let mut mismatch = finding("adapter_digest_mismatch", &path);
    mismatch["message"] = json!(format!(
        "expected digest {expected}, actual digest {actual}"
    ));
    Some(mismatch)
}

fn finding(code: &str, path: &str) -> Value {
    json!({"workItemId": "repository", "code": code, "path": path, "severity": "error"})
}

fn legacy_value_text(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => legacy_quoted(value),
        Value::Array(values) => {
            let entries = values.iter().map(legacy_value_text).collect::<Vec<_>>();
            format!("[{}]", entries.join(", "))
        }
        Value::Object(values) => {
            let entries = values
                .iter()
                .map(|(key, value)| format!("{}: {}", legacy_quoted(key), legacy_value_text(value)))
                .collect::<Vec<_>>();
            format!("{{{}}}", entries.join(", "))
        }
    }
}

fn legacy_quoted(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut output = String::from(quote);
    for c in value.chars() {
        match c {
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\\' => output.push_str("\\\\"),
            c if c == quote => {
                output.push('\\');
                output.push(c);
            }
            c if c.is_control() => {
                let value = u32::from(c);
                if value <= 0xff {
                    output.push_str(&format!("\\x{value:02x}"));
                } else {
                    output.push_str(&format!("\\u{value:04x}"));
                }
            }
            c => output.push(c),
        }
    }
    output.push(quote);
    output
}
