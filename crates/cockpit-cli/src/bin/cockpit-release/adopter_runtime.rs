use std::{env::consts, fs, path::PathBuf, process::Command};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use cockpit_release::{
    archive::{ArchiveTarget, copy_adopter_executable},
    manifest::sha256_file,
};
use serde_json::{Value, json};

use crate::adopter_download::UpgradeLabel;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) archive: PathBuf,
    #[arg(long)]
    pub(crate) archive_digest: String,
    #[arg(long)]
    pub(crate) directory: PathBuf,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long)]
    pub(crate) version: String,
    #[arg(long, value_enum)]
    pub(crate) upgrade_label: Option<UpgradeLabel>,
}

pub(crate) fn pin(inputs: Inputs) -> Result<Value> {
    let native_target = match (consts::OS, consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        (os, arch) => bail!("unsupported adopter host {os}/{arch}"),
    };
    ensure!(
        inputs.target == native_target,
        "requested target does not match the adopter host"
    );
    let target = ArchiveTarget::from_rust_target(&inputs.target)?;
    ensure!(
        fs::symlink_metadata(&inputs.directory)?.is_dir()
            && fs::read_dir(&inputs.directory)?.next().is_none(),
        "Runtime destination must be an empty regular directory"
    );
    ensure!(
        fs::symlink_metadata(&inputs.archive)?.is_file()
            && sha256_file(&inputs.archive)? == inputs.archive_digest,
        "Runtime archive changed after download verification"
    );

    let directory = crate::adopter_platform::canonical_command_path(&inputs.directory)?;
    let mut executable = tempfile::Builder::new()
        .suffix(".exe")
        .tempfile_in(&directory)?;
    copy_adopter_executable(&inputs.archive, target, executable.as_file_mut())?;
    ensure!(
        sha256_file(&inputs.archive)? == inputs.archive_digest,
        "Runtime archive changed during extraction"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        executable
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    let executable = executable.into_temp_path();
    let digest = sha256_file(&executable)?;
    let output = crate::adopter_platform::output(
        Command::new(&executable)
            .arg("--version")
            .current_dir(&directory),
    )
    .context("run isolated Runtime version probe")?;
    ensure!(
        output.status.success(),
        "accepted Runtime version probe failed"
    );
    let version_output = std::str::from_utf8(&output.stdout)?;
    if let Some(label) = inputs.upgrade_label {
        ensure!(
            upgrade_version_matches(version_output, &inputs.version),
            "{} binary version mismatch",
            label.as_str()
        );
    } else {
        let mut fields = version_output.split_whitespace();
        ensure!(
            fields.next() == Some("ai-cockpit") && fields.next() == Some(inputs.version.as_str()),
            "accepted Runtime version does not match candidate tag"
        );
    }
    ensure!(
        sha256_file(&executable)? == digest,
        "Runtime changed during version probe"
    );
    executable.persist_noclobber(directory.join(target.executable_name))?;
    Ok(json!({"version": inputs.version, "digest": format!("sha256:{digest}")}))
}

fn upgrade_version_matches(output: &str, version: &str) -> bool {
    output
        .split_terminator('\n')
        .rev()
        .map(|line| {
            line.split([' ', '\t'])
                .filter(|field| !field.is_empty())
                .nth(1)
                .unwrap_or_default()
        })
        .skip_while(|field| field.is_empty())
        .eq([version])
}
