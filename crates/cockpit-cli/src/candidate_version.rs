use cockpit_release::{
    ReleaseError,
    version_consistency::{CandidateVersionReport, CandidateVersionTag, assess_candidate_version},
};
use std::{path::Path, process::Command};

pub fn validate_candidate_snapshot(
    repository: &Path,
    revision: &str,
    tag: &str,
) -> Result<CandidateVersionReport, ReleaseError> {
    let tag = CandidateVersionTag::parse(tag)?;
    let commit = Command::new("git")
        .current_dir(repository)
        .args([
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{revision}^{{commit}}"),
        ])
        .output()?;
    if !commit.status.success() {
        return Err(ReleaseError::Invalid(
            "cannot resolve candidate commit".into(),
        ));
    }
    let commit = String::from_utf8_lossy(&commit.stdout);
    assess_candidate_version(tag, |file| {
        let output = Command::new("git")
            .current_dir(repository)
            .args(["show", &format!("{}:{}", commit.trim(), file.as_path())])
            .output()?;
        Ok(output.status.success().then_some(output.stdout))
    })
}
