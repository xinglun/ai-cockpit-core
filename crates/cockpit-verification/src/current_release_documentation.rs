use serde_json::Value;
use std::{
    fs,
    io::{ErrorKind, Read},
    path::Path,
};

pub(super) const DECLARATION: &str = "docs/release/current-release.json";
const MAX_DECLARATION_BYTES: u64 = 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Status {
    NotReleased,
    Verified,
}

impl Status {
    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::NotReleased => "リリース状況: 未公開（公開・受け入れ検証の宣言なし）",
            Self::Verified => "リリース状況: 宣言されたターゲットの公開と受け入れ検証を確認済み",
        }
    }
}

pub(crate) fn check(
    root: &Path,
    verify_release: impl FnOnce() -> Result<Value, String>,
) -> Result<Status, String> {
    for directory in ["docs", "docs/release"] {
        match fs::symlink_metadata(root.join(directory)) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(format!("{directory}: expected a real directory")),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Status::NotReleased),
            Err(error) => return Err(format!("{directory}: {error}")),
        }
    }
    let path = root.join(DECLARATION);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(format!("{DECLARATION}: expected a regular file")),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Status::NotReleased),
        Err(error) => return Err(format!("{DECLARATION}: {error}")),
    }
    let mut declared = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_DECLARATION_BYTES + 1)
                .read_to_end(&mut declared)
        })
        .map_err(|error| format!("{DECLARATION}: {error}"))?;
    if declared.len() as u64 > MAX_DECLARATION_BYTES {
        return Err(format!("{DECLARATION}: release declaration is too large"));
    }

    let verified = verify_release().map_err(|error| format!("{DECLARATION}: {error}"))?;
    let mut expected = serde_json::to_vec_pretty(&verified).map_err(|error| error.to_string())?;
    expected.push(b'\n');
    if declared != expected {
        return Err(format!(
            "{DECLARATION}: declaration differs from independently verified release evidence"
        ));
    }
    Ok(Status::Verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn current_release_requires_exact_declaration_of_verified_evidence() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(DECLARATION);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let verified = json!({
            "repository": "synthetic/current-project",
            "target": "x86_64-apple-darwin",
            "run": {"id": 112, "attempt": 2}
        });
        let declare = |claim: &Value| {
            fs::write(
                &path,
                format!("{}\n", serde_json::to_string_pretty(claim).unwrap()),
            )
            .unwrap();
        };
        declare(&verified);
        assert_eq!(
            check(root.path(), || Ok(verified.clone())).unwrap(),
            Status::Verified
        );

        for (key, replacement) in [
            ("repository", json!("synthetic/different-project")),
            ("target", json!("aarch64-apple-darwin")),
            ("run", json!({"id": 112, "attempt": 1})),
            ("status", json!("passed")),
        ] {
            let mut claim = verified.clone();
            claim[key] = replacement;
            declare(&claim);
            assert!(check(root.path(), || Ok(verified.clone())).is_err());
        }
        fs::write(&path, b"{}\n").unwrap();
        assert!(
            check(root.path(), || Err(
                "missing independent install evidence".into()
            ))
            .is_err()
        );
    }
}
