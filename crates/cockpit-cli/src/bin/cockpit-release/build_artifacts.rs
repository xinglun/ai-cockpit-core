use std::{
    error::Error,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use cockpit_release::{
    archive::{
        ArchiveKind, ArchiveRecord, ArchiveTarget, PackageInput, copy_adopter_executable,
        inspect_archive, package_archive,
    },
    manifest::{ReleaseManifest, sha256_file},
    sbom::{bind_sbom_file, validate_sbom_binding},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct CargoMetadata {
    packages: Vec<CargoPackage>,
}

#[derive(Deserialize)]
struct CargoPackage {
    name: String,
    version: String,
}

struct BuildArtifacts {
    target: ArchiveTarget,
    version: String,
    stem: String,
}

impl BuildArtifacts {
    fn from_metadata(target: &str, metadata: &[u8]) -> Result<Self, Box<dyn Error>> {
        let target = ArchiveTarget::from_rust_target(target)?;
        let version = cockpit_cli_version(metadata)?;
        let stem = format!("ai-cockpit-v{version}-{}", target.rust_target);
        Ok(Self {
            target,
            version,
            stem,
        })
    }

    fn dist_file(&self, extension: &str) -> PathBuf {
        Path::new("dist").join(format!("{}.{extension}", self.stem))
    }

    fn archive(&self) -> PathBuf {
        self.dist_file(match self.target.kind {
            ArchiveKind::TarGz => "tar.gz",
            ArchiveKind::Zip => "zip",
        })
    }
}

fn cockpit_cli_version(metadata: &[u8]) -> Result<String, Box<dyn Error>> {
    let metadata: CargoMetadata = serde_json::from_slice(metadata)?;
    let mut cli_packages = metadata
        .packages
        .into_iter()
        .filter(|p| p.name == "cockpit-cli");
    let package = cli_packages
        .next()
        .ok_or("Cargo metadata has no cockpit-cli package")?;
    if cli_packages.next().is_some() {
        return Err("Cargo metadata has multiple cockpit-cli packages".into());
    }
    Ok(package.version)
}

pub(crate) fn workspace_version() -> Result<String, Box<dyn Error>> {
    cockpit_cli_version(&cargo_metadata()?)
}

fn cargo_metadata() -> Result<Vec<u8>, Box<dyn Error>> {
    let output = Command::new("cargo")
        .args(["metadata", "--locked", "--format-version", "1"])
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(format!("cargo metadata failed ({})", output.status).into());
    }
    Ok(output.stdout)
}

pub(crate) fn print_archive_record(record: &ArchiveRecord) -> Result<(), Box<dyn Error>> {
    println!(
        "{}",
        serde_json::to_string(&serde_json::json!({
            "filename": record.filename,
            "bytes": record.bytes,
            "sha256": record.sha256,
        }))?
    );
    Ok(())
}

pub(crate) fn package(target: &str) -> Result<(), Box<dyn Error>> {
    let metadata = cargo_metadata()?;
    let artifacts = BuildArtifacts::from_metadata(target, &metadata)?;
    let readme = PathBuf::from("dist/README");
    fs::create_dir_all("dist")?;
    fs::write(
        &readme,
        format!("ai-cockpit {} archive for {target}\n", artifacts.version),
    )?;
    let record = package_archive(
        &PackageInput {
            executable: Path::new("target")
                .join(target)
                .join("release")
                .join(artifacts.target.executable_name),
            license: PathBuf::from("LICENSE"),
            readme,
            target: artifacts.target,
        },
        &artifacts.archive(),
    )?;
    print_archive_record(&record)?;
    fs::write(artifacts.dist_file("cargo.json"), metadata)?;
    Ok(())
}

pub(crate) fn bind_sbom(target: &str) -> Result<(), Box<dyn Error>> {
    let artifacts = BuildArtifacts::from_metadata(target, &cargo_metadata()?)?;
    let sbom = artifacts.dist_file("spdx.json");
    fs::rename(format!("dist/sbom-spdx-{target}.json"), &sbom)?;
    let archive = artifacts.archive();
    bind_sbom_file(&sbom, &archive, artifacts.target, &artifacts.version)?;
    validate_sbom_binding(&sbom, &archive, artifacts.target, &artifacts.version)?;
    Ok(())
}

pub(crate) fn verify_smoke_archive(dist: &Path, target: &str) -> Result<String, Box<dyn Error>> {
    let target = ArchiveTarget::from_rust_target(target)?;
    let manifest =
        ReleaseManifest::parse_str(&fs::read_to_string(dist.join("release-manifest.json"))?)?;
    let archive = &manifest
        .artifacts()
        .iter()
        .find(|artifact| artifact.target == target.rust_target)
        .ok_or_else(|| {
            format!(
                "release manifest has no archive for target {}",
                target.rust_target
            )
        })?
        .archive;
    let archive_name = &archive.filename;
    let checksums = fs::read_to_string(dist.join("SHA256SUMS"))?;
    let mut matches = checksums.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let digest = fields.next()?;
        (fields.next()? == archive_name).then_some(digest)
    });
    let expected = matches
        .next()
        .filter(|_| matches.next().is_none())
        .ok_or_else(|| format!("SHA256SUMS must contain exactly one entry for {archive_name}"))?;
    let path = dist.join(archive_name);
    let metadata = fs::symlink_metadata(&path)?;
    if !metadata.file_type().is_file() || metadata.len() != archive.bytes {
        return Err(
            format!("archive file or size does not match the manifest for {archive_name}").into(),
        );
    }
    let actual = sha256_file(&path)?;
    let matched = match target.kind {
        ArchiveKind::TarGz => expected == actual,
        ArchiveKind::Zip => expected.eq_ignore_ascii_case(&actual),
    };
    if !matched || actual != archive.sha256 {
        return Err(format!("archive checksum mismatch for {archive_name}").into());
    }
    Ok(archive_name.clone())
}

pub(crate) fn run_smoke_archive(dist: &Path, target: &str) -> Result<ExitCode, Box<dyn Error>> {
    let filename = verify_smoke_archive(dist, target)?;
    let target = ArchiveTarget::from_rust_target(target)?;
    let intel = if target.rust_target == "x86_64-apple-darwin" {
        Some(verify_intel_smoke_host(dist)?)
    } else {
        None
    };
    let archive = dist.join(filename);
    inspect_archive(&archive, target)?;
    let scratch = tempfile::tempdir()?;
    let executable = scratch.path().join(target.executable_name);
    let mut file = File::create_new(&executable)?;
    copy_adopter_executable(&archive, target, &mut file)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    drop(file);
    if let Some(version) = intel {
        require_observation(
            "lipo",
            &[std::ffi::OsStr::new("-archs"), executable.as_os_str()],
            "x86_64",
        )?;
        let expected = format!("ai-cockpit {version}");
        require_observation(&executable, &[std::ffi::OsStr::new("--version")], &expected)?;
        return Ok(ExitCode::SUCCESS);
    }
    for argument in ["--version", "--help"] {
        let mut command = Command::new(&executable);
        command.arg(argument);
        if argument == "--help" {
            command.stdout(Stdio::null());
        }
        let status = command.status()?;
        if !status.success() {
            eprintln!("staged Runtime {argument} failed: {status}");
            return Ok(ExitCode::from(
                status
                    .code()
                    .and_then(|code| u8::try_from(code).ok())
                    .unwrap_or(1),
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn verify_intel_smoke_host(dist: &Path) -> Result<String, Box<dyn Error>> {
    use std::ffi::OsStr;
    require_observation("uname", &[OsStr::new("-s")], "Darwin")?;
    require_observation("uname", &[OsStr::new("-m")], "x86_64")?;
    require_observation(
        "lipo",
        &[OsStr::new("-archs"), std::env::current_exe()?.as_os_str()],
        "x86_64",
    )?;
    let manifest =
        ReleaseManifest::parse_str(&fs::read_to_string(dist.join("release-manifest.json"))?)?;
    manifest.validate_staged(dist)?;
    Ok(manifest.version)
}

fn require_observation(
    program: impl AsRef<std::ffi::OsStr>,
    arguments: &[&std::ffi::OsStr],
    expected: &str,
) -> Result<(), Box<dyn Error>> {
    let program = program.as_ref();
    let output = Command::new(program).args(arguments).output()?;
    let observed = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || observed.trim_end_matches(['\n', '\r']) != expected {
        return Err(format!(
            "{program:?} {arguments:?} expected {expected:?}, observed {observed:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(())
}

pub(crate) fn seal_platform_helper(lane: &str) -> anyhow::Result<()> {
    use anyhow::{Context, bail, ensure};
    use std::io::Write;

    let executable = std::env::current_exe()?;
    let (os, arch, basename) = match lane {
        "ubuntu-x86_64" => ("linux", "x86_64", "cockpit-release"),
        "ubuntu-arm64" => ("linux", "aarch64", "cockpit-release"),
        "macos-arm64" => ("macos", "aarch64", "cockpit-release"),
        "macos-x86_64" => ("macos", "x86_64", "cockpit-release"),
        "windows-x86_64" => ("windows", "x86_64", "cockpit-release.exe"),
        _ => bail!("unsupported release helper matrix lane: {lane}"),
    };
    ensure!(
        (std::env::consts::OS, std::env::consts::ARCH) == (os, arch)
            && executable.file_name().and_then(|name| name.to_str()) == Some(basename),
        "release helper does not match matrix lane {lane}"
    );
    if os == "macos" {
        let target = format!("{arch}-apple-darwin");
        crate::homebrew_smoke::check_native_mac(
            &executable,
            crate::homebrew_smoke::mac_architecture(&target)?,
        )?;
    }
    let digest = cockpit_release::manifest::sha256_file(&executable)?;
    let directory = executable
        .parent()
        .context("release helper has no parent")?;
    let mut sidecar = tempfile::NamedTempFile::new_in(directory)?;
    writeln!(sidecar, "{digest}  {basename}")?;
    sidecar.persist(directory.join("cockpit-release.sha256"))?;
    Ok(())
}

pub(crate) fn verify_macos_runtime(target: &str) -> anyhow::Result<()> {
    let architecture = crate::homebrew_smoke::mac_architecture(target)?;
    let executable = std::env::current_dir()?
        .join("target")
        .join(target)
        .join("release/ai-cockpit");
    crate::homebrew_smoke::check_native_mac(&executable, architecture)
}

#[cfg(test)]
mod tests {
    use super::cockpit_cli_version;

    #[test]
    fn workspace_version_requires_exactly_one_typed_cli_package() {
        let valid = br#"{"packages":[{"name":"other","version":"9.0.0"},{"name":"cockpit-cli","version":"1.2.3"}]}"#;
        assert_eq!(cockpit_cli_version(valid).unwrap(), "1.2.3");
        for (metadata, diagnostic) in [
            (br#"{"packages":[]}"#.as_slice(), "no cockpit-cli package"),
            (br#"{"packages":[{"name":"cockpit-cli","version":"1.2.3"},{"name":"cockpit-cli","version":"1.2.3"}]}"#.as_slice(), "multiple cockpit-cli packages"),
            (br#"{"packages":[{"name":"cockpit-cli","version":123}]}"#.as_slice(), "invalid type"),
            (b"{".as_slice(), "EOF"),
        ] {
            let error = cockpit_cli_version(metadata).unwrap_err();
            assert!(error.to_string().contains(diagnostic), "{error}");
        }
    }
}
