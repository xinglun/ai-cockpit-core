use anyhow::{Context, Result, ensure};
use cap_std::{ambient_authority, fs::Dir};
use cockpit_release_platform_verifier::regular;
use sha2::{Digest, Sha256};
use std::{env, fs, io, io::Write, path::Path};

const DRIVER: &str = "cockpit-ci-verify-release-helper";

fn bind(driver: &Path, workflow: &str, checkout: &str, run: &str, attempt: &str) -> Result<String> {
    ensure!(
        matches!(workflow.len(), 40 | 64)
            && workflow.bytes().all(|byte| byte.is_ascii_hexdigit())
            && checkout == workflow,
        "staged driver source is not the immutable workflow revision"
    );
    ensure!(
        numeric_identity(run, 20) && numeric_identity(attempt, 8),
        "staged driver requires the current run and producer attempt"
    );
    ensure!(
        driver.file_name().is_some_and(|name| name == DRIVER),
        "unexpected staged driver executable"
    );
    let checksum = digest(driver, DRIVER)?;
    Ok(format!(
        "sha256={checksum}\nworkflow_revision={workflow}\nrun_id={run}\nattempt={attempt}\n"
    ))
}

fn digest(driver: &Path, name: &str) -> Result<String> {
    let directory = Dir::open_ambient_dir(
        driver
            .parent()
            .context("staged driver executable directory missing")?,
        ambient_authority(),
    )?;
    let mut file = regular(&directory, name)?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest)?;
    Ok(hex::encode(digest.finalize()))
}

fn bind_public(
    driver: &Path,
    workflow: &str,
    checkout: &str,
    run: &str,
    attempt: &str,
) -> Result<String> {
    let mut binding = bind(driver, workflow, checkout, run, attempt)?;
    let close = "cockpit-ci-release-close";
    let checksum = digest(&driver.with_file_name(close), close)?;
    binding.push_str(&format!("close_sha256={checksum}\n"));
    Ok(binding)
}

fn numeric_identity(value: &str, maximum_digits: usize) -> bool {
    !value.is_empty()
        && value.len() <= maximum_digits
        && !value.starts_with('0')
        && value.bytes().all(|byte| byte.is_ascii_digit())
}

pub(super) fn seal(public: bool) -> Result<()> {
    let bind_driver = if public { bind_public } else { bind };
    let binding = bind_driver(
        &env::current_exe()?,
        &env::var("GITHUB_WORKFLOW_SHA")?,
        &env::var("WORKFLOW_CHECKOUT")?,
        &env::var("GITHUB_RUN_ID")?,
        &env::var("GITHUB_RUN_ATTEMPT")?,
    )?;
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    fs::OpenOptions::new()
        .append(true)
        .open(output)?
        .write_all(binding.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_only_the_exact_driver_bytes_workflow_run_and_attempt() {
        let scratch = tempfile::tempdir().unwrap();
        let driver = scratch.path().join(DRIVER);
        fs::write(&driver, b"driver fixture").unwrap();
        let revision = "a".repeat(40);
        let digest = hex::encode(Sha256::digest(b"driver fixture"));
        let binding = bind(&driver, &revision, &revision, "913", "2").unwrap();
        assert_eq!(
            binding,
            format!("sha256={digest}\nworkflow_revision={revision}\nrun_id=913\nattempt=2\n")
        );
        assert!(bind(&driver, &revision, &"b".repeat(40), "913", "2").is_err());
        for (run, attempt) in [
            ("0", "1"),
            ("1\nother=value", "2"),
            ("913", "02"),
            ("913", "0"),
        ] {
            assert!(bind(&driver, &revision, &revision, run, attempt).is_err());
        }
        fs::remove_file(&driver).unwrap();
        assert!(bind(&driver, &revision, &revision, "913", "2").is_err());
    }
}

#[cfg(test)]
#[test]
fn seals_the_pair_of_public_drivers_and_rejects_an_incomplete_pair() {
    let scratch = tempfile::tempdir().unwrap();
    let primary = scratch.path().join(DRIVER);
    let companion = scratch.path().join("cockpit-ci-release-close");
    fs::write(&primary, b"verify fixture").unwrap();
    let revision = "a".repeat(40);
    assert!(bind_public(&primary, &revision, &revision, "913", "2").is_err());
    fs::write(&companion, b"close fixture").unwrap();
    let binding = bind_public(&primary, &revision, &revision, "913", "2").unwrap();
    assert!(binding.contains(&format!(
        "sha256={}",
        hex::encode(Sha256::digest(b"verify fixture"))
    )));
    assert!(binding.contains(&format!(
        "close_sha256={}",
        hex::encode(Sha256::digest(b"close fixture"))
    )));
    assert!(bind_public(&primary, &revision, &"b".repeat(40), "913", "2").is_err());
    assert!(bind_public(&primary, &revision, &revision, "913", "0").is_err());
}
