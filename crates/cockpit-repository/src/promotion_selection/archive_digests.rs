use crate::promotion_evidence_input::python_non_finite_constants_as_zero;
use cockpit_core::Digest;
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(super) enum Check {
    Matches,
    Mismatch,
    Unreadable {
        record: &'static str,
        reason: String,
    },
}

pub(super) fn check(root: &Path, work_item_id: &str) -> Check {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let Ok(text) = fs::read_to_string(manifest_path) else {
        return Check::Mismatch;
    };
    let normalized = python_non_finite_constants_as_zero(&text);
    let parse_text = normalized.as_deref().unwrap_or(&text);
    let manifest = match serde_json::from_str::<Value>(parse_text) {
        Ok(Value::Object(manifest)) => manifest,
        _ => return Check::Mismatch,
    };
    let Some(files) = manifest.get("files").and_then(Value::as_object) else {
        return Check::Matches;
    };
    for name in ["contract", "summary", "outcome"] {
        let Some(expected) = files.get(&format!("{name}Digest")).and_then(Value::as_str) else {
            return Check::Mismatch;
        };
        let path = archive.join(format!("{work_item_id}.{name}.json"));
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Check::Mismatch,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Check::Mismatch;
            }
            Err(error) => return unreadable(name, error),
        }
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => return unreadable(name, error),
        };
        if Digest::sha256_bytes(&bytes).as_str() != expected {
            return Check::Mismatch;
        }
    }
    Check::Matches
}

fn unreadable(record: &'static str, error: std::io::Error) -> Check {
    Check::Unreadable {
        record,
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Check, Digest, check};
    use serde_json::json;
    use std::fs;

    #[test]
    fn checks_archive_manifests_and_exact_record_bytes() {
        let repository = tempfile::tempdir().expect("archive fixture");
        let root = repository.path();
        let archive = root.join(".ai/work-items/archive");
        fs::create_dir_all(&archive).expect("archive directory");
        let id = "WI-701-archive-digests";
        let manifest = archive.join(format!("{id}.archive.json"));
        let inspect = || check(root, id);
        assert!(matches!(inspect(), Check::Mismatch));
        for (content, expected) in [
            ("{}", Check::Matches),
            (r#"{"files":null}"#, Check::Matches),
            (r#"{"files":[]}"#, Check::Matches),
            (r#"{"files":NaN}"#, Check::Matches),
            (r#"{"files":{}}"#, Check::Mismatch),
            (r#"{"files":{"contractDigest":64}}"#, Check::Mismatch),
            (r#"{"files":"#, Check::Mismatch),
            ("[]", Check::Mismatch),
            (r#"{"notes":"\uD800"}"#, Check::Mismatch),
        ] {
            fs::write(&manifest, content).expect("write archive manifest");
            assert_eq!(inspect(), expected, "{content}");
        }
        let mut files = serde_json::Map::new();
        for name in ["contract", "summary", "outcome"] {
            let bytes = format!("{{\"record\": \"{name}\"}}\n");
            fs::write(archive.join(format!("{id}.{name}.json")), &bytes).expect("archive record");
            files.insert(
                format!("{name}Digest"),
                json!(Digest::sha256_bytes(bytes.as_bytes()).as_str()),
            );
        }
        fs::write(&manifest, json!({"files": files}).to_string()).expect("bound archive manifest");
        assert!(matches!(inspect(), Check::Matches));
        fs::write(archive.join(format!("{id}.outcome.json")), "{}").expect("changed outcome");
        assert!(matches!(inspect(), Check::Mismatch));
    }
}
