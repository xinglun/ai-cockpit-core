use serde::Serialize;

use super::{invalid, is_plain_semantic_version};
use crate::ReleaseError;

#[derive(Debug, Serialize)]
pub struct CandidateVersionReport {
    version: Option<String>,
    problems: Vec<String>,
}

pub struct CandidateVersionTag<'a> {
    label: &'a str,
    wanted: &'a str,
}

impl<'a> CandidateVersionTag<'a> {
    pub fn parse(label: &'a str) -> Result<Self, ReleaseError> {
        let wanted = label
            .strip_prefix('v')
            .filter(|version| is_plain_semantic_version(version))
            .ok_or_else(|| invalid("expected a canonical semantic version label"))?;
        Ok(Self { label, wanted })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidateVersionFile {
    WorkspaceManifest,
    WorkspaceLock,
}

impl CandidateVersionFile {
    pub fn as_path(self) -> &'static str {
        match self {
            Self::WorkspaceManifest => "Cargo.toml",
            Self::WorkspaceLock => "Cargo.lock",
        }
    }
}

pub fn assess_candidate_version(
    tag: CandidateVersionTag<'_>,
    mut read: impl FnMut(CandidateVersionFile) -> Result<Option<Vec<u8>>, ReleaseError>,
) -> Result<CandidateVersionReport, ReleaseError> {
    let CandidateVersionTag { label: tag, wanted } = tag;
    let mut report = CandidateVersionReport {
        version: None,
        problems: Vec::new(),
    };
    let Some(manifest) = read(CandidateVersionFile::WorkspaceManifest)? else {
        report
            .problems
            .push("candidate has no workspace Cargo.toml to carry the software version".into());
        return Ok(report);
    };
    let parse = |content: &[u8], path| -> Result<toml::Value, ReleaseError> {
        let content =
            std::str::from_utf8(content).map_err(|error| invalid(format!("{path}: {error}")))?;
        toml::from_str(content).map_err(|error| invalid(format!("{path}: {error}")))
    };
    let manifest = parse(&manifest, "Cargo.toml")?;
    let Some(version) = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .filter(|version| !version.is_empty())
    else {
        report
            .problems
            .push("candidate Cargo.toml declares no [workspace.package] version".into());
        return Ok(report);
    };
    report.version = Some(version.into());
    if version != wanted {
        report.problems.push(format!("candidate software version is {version} but the target tag {tag} requires {wanted}; update the candidate version (and re-verify the affected checks) before tagging"));
    }
    if let Some(lock) = read(CandidateVersionFile::WorkspaceLock)? {
        let lock = parse(&lock, "Cargo.lock")?;
        let packages = match lock.get("package") {
            Some(value) => value
                .as_array()
                .ok_or_else(|| invalid("Cargo.lock: package must be an array of tables"))?
                .as_slice(),
            None => &[],
        };
        let mut stale = std::collections::BTreeSet::new();
        for (index, package) in packages.iter().enumerate() {
            let field = |key| {
                package
                    .get(key)
                    .and_then(toml::Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        invalid(format!(
                            "Cargo.lock: package #{} requires a nonempty string {key}",
                            index + 1
                        ))
                    })
            };
            let name = field("name")?;
            let version = field("version")?;
            if name.starts_with("cockpit-") && version != wanted {
                stale.insert(name);
            }
        }
        if !stale.is_empty() {
            report.problems.push(format!(
                "Cargo.lock workspace packages not at {wanted}: {}",
                stale.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    Ok(report)
}
