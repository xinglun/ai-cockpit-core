use anyhow::{Context, Result, anyhow, ensure};
use cockpit_release::{
    archive::{ArchiveKind, ArchiveTarget, copy_adopter_executable, inspect_archive},
    manifest::sha256_file,
    sbom::validate_sbom_binding,
};
use cockpit_verification::{VerificationCommand, VerificationReusePolicy, execute_bounded};
use serde_json::{Value, json};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const MODE: &str = "source_only_preview";

pub(super) fn run(target: &str) -> Result<()> {
    ensure!(
        env::var("PLAN_MODE").as_deref() == Ok(MODE)
            && !env::var("GITHUB_REF").is_ok_and(|value| value.starts_with("refs/tags/")),
        "native archive installation is only for no-tag source preview"
    );
    let target = ArchiveTarget::from_rust_target(target)?;
    require_native_target(target)?;
    #[cfg(windows)]
    let _native = crate::adopter_platform::NativeAcceptance::enter()?;

    let receipt_root = crate::adopter_platform::canonical_command_path(Path::new(
        &env::var_os("RUNNER_TEMP")
            .context("preview requires a dedicated runner temporary directory")?,
    ))?;
    let receipt = receipt_root.join("preview-native-install.json");
    ensure!(!receipt.exists(), "preview install receipt already exists");
    let version =
        crate::build_artifacts::workspace_version().map_err(|error| anyhow!("{error}"))?;
    let stem = format!("ai-cockpit-v{version}-{}", target.rust_target);
    let extension = match target.kind {
        ArchiveKind::TarGz => "tar.gz",
        ArchiveKind::Zip => "zip",
    };
    let scratch = tempfile::tempdir_in(&receipt_root)?;
    let root = crate::adopter_platform::canonical_command_path(scratch.path())?;
    let archive = root.join(format!("{stem}.{extension}"));
    let sbom = root.join(format!("{stem}.spdx.json"));
    for path in [&archive, &sbom] {
        let original = Path::new("dist").join(path.file_name().context("preview artifact name")?);
        ensure!(
            fs::symlink_metadata(&original)?.file_type().is_file(),
            "preview archive and SBOM must be regular files"
        );
        fs::copy(original, path)?;
    }
    let archive_sha = sha256_file(&archive)?;
    let sbom_sha = sha256_file(&sbom)?;
    let (revision, tree) =
        crate::ci_aggregate::verify_preview_build_source(target, &archive_sha, &sbom_sha)?;
    let bound = validate_sbom_binding(&sbom, &archive, target, &version)?;
    inspect_archive(&archive, target)?;

    let installed = root.join("installed");
    let repository = root.join("repository");
    fs::create_dir(&installed)?;
    fs::create_dir(&repository)?;
    let executable = installed.join(target.executable_name);
    let mut payload = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&executable)?;
    copy_adopter_executable(&archive, target, &mut payload)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        payload.set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    drop(payload);
    let executable_sha = sha256_file(&executable)?;
    ensure!(
        executable_sha == bound.binary_sha256,
        "installed preview executable does not match the sealed SBOM"
    );
    let isolated = PreviewCommands::new(&root, &repository)?;
    #[cfg(target_os = "macos")]
    isolated.check_native_mac(&executable, target)?;
    let observed = isolated.output("version", &executable, &["--version"])?;
    ensure!(
        observed.trim_end_matches(['\r', '\n']) == format!("ai-cockpit {version}"),
        "installed preview Runtime version does not match the sealed package version"
    );
    isolated.output("git-init", &isolated.git, &["init", "--quiet"])?;
    ensure!(
        !repository.join(".ai").exists(),
        "preview fixture already attached"
    );
    let attached: Value = serde_json::from_str(&isolated.output(
        "attach",
        &executable,
        &["attach", "--repo", ".", "--non-interactive"],
    )?)?;
    let status: Value = serde_json::from_str(&isolated.output(
        "status",
        &executable,
        &["status", "--repo", ".", "--json"],
    )?)?;
    verify_onboarding(&repository, &attached, &status)?;
    let value = json!({
        "schemaVersion": 1,
        "kind": "native_archive_preview_only",
        "target": target.rust_target,
        "version": version,
        "sourceRevision": revision,
        "sourceTree": tree,
        "archiveSha256": archive_sha,
        "sbomSha256": sbom_sha,
        "installedExecutableSha256": executable_sha,
        "checks": ["archive_install", "version", "fresh_git_attach", "attached_status"],
    });
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(receipt)?;
    file.write_all(&serde_json::to_vec_pretty(&value)?)?;
    Ok(())
}

fn require_native_target(target: ArchiveTarget) -> Result<()> {
    let native = match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        _ => anyhow::bail!("unsupported native preview installation host"),
    };
    ensure!(
        target.rust_target == native,
        "preview target does not match native host"
    );
    Ok(())
}

fn verify_onboarding(repository: &Path, attached: &Value, status: &Value) -> Result<()> {
    ensure!(
        fs::symlink_metadata(repository.join(".ai"))?
            .file_type()
            .is_dir(),
        "installed preview did not create a regular .ai directory"
    );
    for artifact in ["cockpit.toml", "project.json", "agent-interface.json"] {
        ensure!(
            fs::symlink_metadata(repository.join(".ai").join(artifact))
                .is_ok_and(|entry| entry.file_type().is_file()),
            "installed preview did not create a regular .ai/{artifact}"
        );
    }
    let id = attached["repositoryId"]
        .as_str()
        .filter(|value| !value.is_empty());
    ensure!(
        id.is_some()
            && id == status["repositoryId"].as_str()
            && status["activeWorkItems"].as_u64() == Some(0)
            && status["archivedWorkItems"].as_u64() == Some(0),
        "installed preview status did not identify the fresh attached repository"
    );
    Ok(())
}

struct PreviewCommands<'a> {
    repository: &'a Path,
    git: PathBuf,
    environment: Vec<(OsString, OsString)>,
}

impl<'a> PreviewCommands<'a> {
    fn new(root: &Path, repository: &'a Path) -> Result<Self> {
        let filename = format!("git{}", env::consts::EXE_SUFFIX);
        let path = env::var_os("PATH").context("preview requires native Git on PATH")?;
        let checkout = env::current_dir()?.canonicalize()?;
        let git = env::split_paths(&path)
            .filter(|directory| directory.is_absolute())
            .map(|directory| directory.join(&filename))
            .filter(|candidate| candidate.is_file())
            .find_map(|candidate| candidate.canonicalize().ok())
            .filter(|candidate| !candidate.starts_with(&checkout))
            .context("preview requires installed Git, not a tool from the candidate checkout")?;
        let home = root.join("home");
        let temp = root.join("tmp");
        let config = root.join("gitconfig");
        for path in [&home, &temp] {
            fs::create_dir(path)?;
        }
        fs::File::create_new(&config)?;
        let git = crate::adopter_platform::canonical_command_path(&git)?;
        let git_directory = git.parent().context("native Git directory")?;
        #[cfg(unix)]
        let native_path =
            env::join_paths([git_directory, Path::new("/usr/bin"), Path::new("/bin")])?;
        #[cfg(windows)]
        let native_path = env::join_paths([git_directory])?;
        let environment = [
            ("HOME", home.as_os_str()),
            ("USERPROFILE", home.as_os_str()),
            ("XDG_CONFIG_HOME", home.as_os_str()),
            ("APPDATA", home.as_os_str()),
            ("LOCALAPPDATA", home.as_os_str()),
            ("TMPDIR", temp.as_os_str()),
            ("TMP", temp.as_os_str()),
            ("TEMP", temp.as_os_str()),
            ("PATH", native_path.as_os_str()),
            ("GIT_CONFIG_GLOBAL", config.as_os_str()),
            ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
            ("GIT_ALLOW_PROTOCOL", OsStr::new("")),
            ("GIT_TERMINAL_PROMPT", OsStr::new("0")),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value.to_owned()))
        .chain(env::var_os("SystemRoot").map(|value| ("SystemRoot".into(), value)))
        .collect();
        Ok(Self {
            repository,
            git,
            environment,
        })
    }

    fn output(&self, phase: &str, executable: &Path, args: &[&str]) -> Result<String> {
        let command = VerificationCommand::new(
            phase,
            executable
                .to_str()
                .context("preview executable path must be UTF-8")?,
            args.iter().map(|value| (*value).into()).collect(),
            VerificationReusePolicy::NeverReuse,
        )
        .with_current_dir(self.repository)
        .with_cleared_environment()
        .with_environment(self.environment.clone())
        .with_timeout_seconds(30);
        let result = execute_bounded(vec![command], 1)?;
        let [record] = result.execution_records.as_slice() else {
            anyhow::bail!("preview {phase} did not produce one terminal execution record");
        };
        ensure!(
            record.spawned && record.passed && !record.timed_out && !record.stdout_truncated,
            "native preview {phase} failed (exit {:?}, deadline exceeded: {})",
            record.exit_code,
            record.timed_out
        );
        Ok(String::from_utf8(hex::decode(&record.stdout_hex)?)?)
    }

    #[cfg(target_os = "macos")]
    fn check_native_mac(&self, executable: &Path, target: ArchiveTarget) -> Result<()> {
        let architecture = crate::homebrew_smoke::mac_architecture(target.rust_target)?;
        let runner = self.output("host-architecture", Path::new("/usr/bin/uname"), &["-m"])?;
        let payload = self.output(
            "payload-architecture",
            Path::new("/usr/bin/lipo"),
            &[
                "-archs",
                executable.to_str().context("preview executable path")?,
            ],
        )?;
        ensure!(
            runner.trim() == architecture && payload.trim() == architecture,
            "preview requires matching native Mach-O and host architectures"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_install_rejects_unattached_or_stale_status() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let attached = json!({"repositoryId": "new-repository"});
        let mut status =
            json!({"repositoryId": "new-repository", "activeWorkItems": 0, "archivedWorkItems": 0});
        assert!(verify_onboarding(root, &attached, &status).is_err());
        fs::create_dir(root.join(".ai")).unwrap();
        for artifact in ["cockpit.toml", "project.json", "agent-interface.json"] {
            fs::File::create_new(root.join(".ai").join(artifact)).unwrap();
        }
        assert!(verify_onboarding(root, &attached, &status).is_ok());
        status["repositoryId"] = json!("stale-repository");
        assert!(verify_onboarding(root, &attached, &status).is_err());
        status["repositoryId"] = json!("new-repository");
        status["activeWorkItems"] = json!(1);
        assert!(verify_onboarding(root, &attached, &status).is_err());
    }
}
