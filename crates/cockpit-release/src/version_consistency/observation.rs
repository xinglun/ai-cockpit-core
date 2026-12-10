use std::{path::Path, process::Command};

use super::{CargoMetadata, invalid};
use crate::ReleaseError;

pub(super) fn read_public_json<const N: usize>(
    repo: &Path,
    args: [&str; N],
    diagnostic: &str,
) -> Result<serde_json::Value, ReleaseError> {
    let output = Command::new("gh")
        .args(args)
        .current_dir(repo)
        .output()
        .map_err(|error| invalid(format!("{diagnostic}: {error}")))?;
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if !output.status.success() {
        return Err(invalid(diagnostic));
    }
    serde_json::from_slice(&output.stdout).map_err(ReleaseError::from)
}

pub(super) fn cargo_metadata(repository: &Path) -> Result<CargoMetadata, ReleaseError> {
    let output = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1"])
        .current_dir(repository)
        .output()?;
    if !output.status.success() {
        let diagnostic = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(invalid(format!(
            "cargo metadata failed{}",
            if diagnostic.is_empty() {
                String::new()
            } else {
                format!(": {diagnostic}")
            }
        )));
    }
    serde_json::from_slice(&output.stdout).map_err(ReleaseError::from)
}
