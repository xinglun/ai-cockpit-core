use std::{collections::BTreeMap, fs, path::Path};

use serde::Deserialize;

use super::{CargoMetadata, CargoPackage, invalid};
use crate::ReleaseError;

pub struct VersionObservationOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub trait VersionObservation {
    fn output(
        &mut self,
        repository: &Path,
        program: &str,
        args: &[&str],
    ) -> std::io::Result<VersionObservationOutput>;
}

pub(super) fn read_public_json<const N: usize>(
    observation: &mut impl VersionObservation,
    repo: &Path,
    args: [&str; N],
    diagnostic: &str,
) -> Result<serde_json::Value, ReleaseError> {
    let output = observation
        .output(repo, "gh", &args)
        .map_err(|error| invalid(format!("{diagnostic}: {error}")))?;
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    if !output.success {
        return Err(invalid(diagnostic));
    }
    serde_json::from_slice(&output.stdout).map_err(ReleaseError::from)
}

pub(super) fn cargo_metadata(
    repository: &Path,
    observation: &mut impl VersionObservation,
) -> Result<CargoMetadata, ReleaseError> {
    let output = observation.output(
        repository,
        "cargo",
        &[
            "metadata",
            "--no-deps",
            "--locked",
            "--offline",
            "--format-version",
            "1",
        ],
    )?;
    if !output.success {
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
    let metadata: CargoMetadata = serde_json::from_slice(&output.stdout)?;
    check_locked_members(repository, &metadata.packages)?;
    Ok(metadata)
}

#[derive(Deserialize)]
struct WorkspaceLock {
    package: Vec<CargoPackage>,
}

fn check_locked_members(repository: &Path, members: &[CargoPackage]) -> Result<(), ReleaseError> {
    let lock = fs::read_to_string(repository.join("Cargo.lock"))
        .map_err(|error| invalid(format!("read Cargo.lock: {error}")))?;
    let lock: WorkspaceLock =
        toml::from_str(&lock).map_err(|error| invalid(format!("invalid Cargo.lock: {error}")))?;
    let mut local = BTreeMap::new();
    for package in lock
        .package
        .iter()
        .filter(|package| package.source.is_none())
    {
        if local
            .insert(package.name.as_str(), package.version.as_str())
            .is_some()
        {
            return Err(invalid(format!(
                "Cargo.lock duplicates local package {}",
                package.name
            )));
        }
    }
    for member in members {
        match local.get(member.name.as_str()).copied() {
            Some(locked) if locked == member.version => {}
            Some(locked) => {
                return Err(invalid(format!(
                    "Cargo.lock has workspace package {} at {locked}, expected {}; regenerate Cargo.lock for the intended manifests",
                    member.name, member.version
                )));
            }
            None => {
                return Err(invalid(format!(
                    "Cargo.lock lacks workspace package {} at {}; regenerate Cargo.lock for the intended manifests",
                    member.name, member.version
                )));
            }
        }
    }
    Ok(())
}
