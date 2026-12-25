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
        let path = file.as_path();
        let listing = Command::new("git")
            .current_dir(repository)
            .args([
                "ls-tree",
                "--full-tree",
                "--name-only",
                "-z",
                commit.trim(),
                "--",
                path,
            ])
            .output()?;
        let listing = classify_candidate_read(path, listing.status.success(), listing.stdout)?;
        if !candidate_file_listed(path, &listing)? {
            return Ok(None);
        }
        let output = Command::new("git")
            .current_dir(repository)
            .args(["show", &format!("{}:{path}", commit.trim())])
            .output()?;
        classify_candidate_read(path, output.status.success(), output.stdout).map(Some)
    })
}

fn classify_candidate_read(
    path: &str,
    success: bool,
    stdout: Vec<u8>,
) -> Result<Vec<u8>, ReleaseError> {
    if !success {
        return Err(ReleaseError::Invalid(format!(
            "cannot read candidate {path}"
        )));
    }
    Ok(stdout)
}

fn candidate_file_listed(path: &str, listing: &[u8]) -> Result<bool, ReleaseError> {
    if listing.is_empty() {
        return Ok(false);
    }
    if listing.strip_suffix(&[0]) == Some(path.as_bytes()) {
        return Ok(true);
    }
    Err(ReleaseError::Invalid(format!(
        "cannot identify candidate {path}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_candidate_version_read_is_not_absence() {
        let result = classify_candidate_read("Cargo.lock", false, Vec::new());
        assert!(result.is_err());
        assert_eq!(
            classify_candidate_read("Cargo.toml", true, b"metadata".to_vec()).unwrap(),
            b"metadata"
        );
    }

    #[test]
    fn candidate_file_listing_distinguishes_absence_from_unrecognized_metadata() {
        assert!(!candidate_file_listed("Cargo.lock", b"").unwrap());
        assert!(candidate_file_listed("Cargo.lock", b"Cargo.lock\0").unwrap());
        assert!(candidate_file_listed("Cargo.lock", b"Cargo.toml\0").is_err());
        assert!(candidate_file_listed("Cargo.lock", b"Cargo.lock").is_err());
    }
}
