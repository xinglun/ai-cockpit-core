use anyhow::{Context, Result, bail, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, OpenOptions},
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::Path,
    process::Command,
};

pub fn verify(root: &Path, target: &str) -> Result<()> {
    let (basename, mac_arch) = match target {
        "x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu" => ("cockpit-release", None),
        "aarch64-apple-darwin" => ("cockpit-release", Some("arm64")),
        "x86_64-apple-darwin" => ("cockpit-release", Some("x86_64")),
        "x86_64-pc-windows-msvc" => ("cockpit-release.exe", None),
        _ => bail!("unregistered release build target: {target}"),
    };
    let root = root.canonicalize()?;
    let workspace = Dir::open_ambient_dir(&root, ambient_authority())?;
    let tools = workspace.open_dir_nofollow("tools")?;
    let mut sidecar = String::new();
    regular(&tools, "cockpit-release.sha256")?
        .take(129)
        .read_to_string(&mut sidecar)?;
    let expected = helper_checksum(&sidecar, basename)?;
    let mut executable = regular(&tools, basename)?;
    let mut digest = Sha256::new();
    io::copy(&mut executable, &mut digest)?;
    ensure!(
        hex::encode(digest.finalize()) == expected,
        "prebuilt release helper digest does not match the artifact"
    );
    if let Some(architecture) = mac_arch {
        for (args, expected) in [(["-s"], "Darwin"), (["-m"], architecture)] {
            let output = Command::new("uname").args(args).output()?;
            ensure!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).trim() == expected,
                "release build runner must be native Darwin {architecture} for {target}"
            );
        }
        let output = Command::new("lipo")
            .arg("-archs")
            .arg(root.join("tools").join(basename))
            .output()?;
        ensure!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).trim() == architecture,
            "prebuilt release helper architecture does not match {target}"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        executable.set_permissions(cap_std::fs::Permissions::from_std(
            std::fs::Permissions::from_mode(0o755),
        ))?;
    }
    Ok(())
}

pub fn regular(directory: &Dir, name: &str) -> Result<File> {
    let file = directory.open_with(
        name,
        OpenOptions::new().read(true).follow(FollowSymlinks::No),
    )?;
    ensure!(
        file.metadata()?.is_file(),
        "{name} must be a regular artifact file"
    );
    Ok(file)
}

pub fn helper_checksum<'a>(sidecar: &'a str, basename: &str) -> Result<&'a str> {
    ensure!(
        sidecar.len() <= 128,
        "release helper checksum receipt is too long"
    );
    let (digest, file) = sidecar
        .trim_end_matches(['\r', '\n'])
        .split_once("  ")
        .context("release helper checksum receipt is malformed")?;
    ensure!(
        file == basename,
        "release helper checksum names a different artifact"
    );
    ensure!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "release helper checksum is not SHA-256"
    );
    Ok(digest)
}
