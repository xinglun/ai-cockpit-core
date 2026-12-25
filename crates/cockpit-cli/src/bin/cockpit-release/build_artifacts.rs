use cockpit_cli::release_observation::ReleaseObservation;
use std::{
    collections::BTreeSet,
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
    workspace_version_with_observation(&mut ReleaseObservation::new())
}

pub(crate) fn workspace_version_with_observation(
    observation: &mut ReleaseObservation,
) -> Result<String, Box<dyn Error>> {
    Ok(
        cockpit_release::version_consistency::validate_workspace_versions(
            Path::new("."),
            observation,
        )?
        .version,
    )
}

fn cargo_metadata(observation: &ReleaseObservation) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut command = Command::new("cargo");
    command.args(["metadata", "--locked", "--format-version", "1"]);
    let output = observation.output(command)?;
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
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
    let metadata = cargo_metadata(&ReleaseObservation::new())?;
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
    let observation = ReleaseObservation::new();
    let artifacts = BuildArtifacts::from_metadata(target, &cargo_metadata(&observation)?)?;
    bind_sbom_at(Path::new("."), &artifacts, &observation)
}

fn bind_sbom_at(
    root: &Path,
    artifacts: &BuildArtifacts,
    observation: &ReleaseObservation,
) -> Result<(), Box<dyn Error>> {
    let target = artifacts.target.rust_target;
    let raw = root.join(format!("dist/sbom-spdx-{target}.json"));
    let destination = root.join(artifacts.dist_file("spdx.json"));
    let raw_bytes = fs::read(&raw)?;
    require_cargo_inventory(&tracked_cargo_lock(root, observation)?, &raw_bytes)?;

    let directory = destination.parent().ok_or("invalid SBOM destination")?;
    let staged = tempfile::tempdir_in(directory)?;
    let sbom = staged
        .path()
        .join(destination.file_name().ok_or("invalid SBOM filename")?);
    fs::write(&sbom, raw_bytes)?;
    let archive = root.join(artifacts.archive());
    bind_sbom_file(&sbom, &archive, artifacts.target, &artifacts.version)?;
    validate_sbom_binding(&sbom, &archive, artifacts.target, &artifacts.version)?;
    fs::rename(sbom, destination)?;
    fs::remove_file(raw)?;
    Ok(())
}

fn tracked_cargo_lock(root: &Path, observation: &ReleaseObservation) -> anyhow::Result<Vec<u8>> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .args(["rev-parse", "--show-toplevel"]);
    let top_level = observation.output(command)?;
    anyhow::ensure!(
        top_level.status.success(),
        "cannot identify the build source Git worktree"
    );
    let top_level = std::str::from_utf8(&top_level.stdout)?
        .strip_suffix('\n')
        .ok_or_else(|| anyhow::anyhow!("invalid build source Git worktree path"))?;
    #[cfg(windows)]
    let top_level = top_level.strip_suffix('\r').unwrap_or(top_level);
    anyhow::ensure!(
        root.canonicalize()? == Path::new(top_level).canonicalize()?,
        "build source does not match the Git worktree root"
    );
    let mut command = Command::new("git");
    command.current_dir(root).args([
        "--no-replace-objects",
        "cat-file",
        "blob",
        "HEAD:Cargo.lock",
    ]);
    let observed = observation.output(command)?;
    anyhow::ensure!(
        observed.status.success(),
        "cannot read tracked Cargo.lock from the build source"
    );
    let working = fs::read(root.join("Cargo.lock"))?;
    anyhow::ensure!(
        observed.stdout == working
            || observed.stdout
                == std::str::from_utf8(&working)?
                    .replace("\r\n", "\n")
                    .as_bytes(),
        "working Cargo.lock differs from the tracked build source"
    );
    Ok(observed.stdout)
}

#[derive(Deserialize)]
struct CargoLock {
    #[serde(default, rename = "package")]
    packages: Vec<LockedPackage>,
}

#[derive(Deserialize)]
struct LockedPackage {
    name: String,
    version: String,
    source: Option<String>,
}

#[derive(Deserialize)]
struct SpdxInventory {
    packages: Vec<SpdxPackage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpdxPackage {
    #[serde(default)]
    external_refs: Vec<SpdxExternalRef>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpdxExternalRef {
    reference_category: String,
    reference_type: String,
    reference_locator: String,
}

fn require_cargo_inventory(lock: &[u8], document: &[u8]) -> anyhow::Result<()> {
    let lock: CargoLock = toml::from_str(std::str::from_utf8(lock)?)?;
    let mut registry_crates = BTreeSet::new();
    for package in lock.packages {
        if package
            .source
            .as_deref()
            .is_some_and(|source| source.starts_with("registry+") || source.starts_with("sparse+"))
        {
            registry_crates.insert((package.name, semver::Version::parse(&package.version)?));
        }
    }
    if registry_crates.is_empty() {
        return Ok(());
    }
    let document: SpdxInventory = serde_json::from_slice(document)?;
    let observed = document
        .packages
        .iter()
        .flat_map(|package| &package.external_refs)
        .filter(|reference| {
            reference.reference_category == "PACKAGE-MANAGER" && reference.reference_type == "purl"
        })
        .filter_map(|reference| cargo_purl(&reference.reference_locator))
        .any(|package| registry_crates.contains(&package));
    anyhow::ensure!(
        observed,
        "build SBOM has no Cargo package matching the tracked Cargo.lock registry inventory"
    );
    Ok(())
}

fn cargo_purl(locator: &str) -> Option<(String, semver::Version)> {
    let package = locator
        .strip_prefix("pkg:cargo/")?
        .split(['?', '#'])
        .next()?;
    let (name, version) = package.split_once('@')?;
    let name = decode_purl_component(name)?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return None;
    }
    Some((
        name,
        semver::Version::parse(&decode_purl_component(version)?).ok()?,
    ))
}

fn decode_purl_component(component: &str) -> Option<String> {
    let mut bytes = component.bytes();
    let mut decoded = Vec::with_capacity(component.len());
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    String::from_utf8(decoded).ok()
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
    let observation = ReleaseObservation::new();
    let filename = verify_smoke_archive(dist, target)?;
    let target = ArchiveTarget::from_rust_target(target)?;
    let intel = if target.rust_target == "x86_64-apple-darwin" {
        Some(verify_intel_smoke_host(dist, &observation)?)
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
            &observation,
            "lipo",
            &[std::ffi::OsStr::new("-archs"), executable.as_os_str()],
            "x86_64",
        )?;
        let expected = format!("ai-cockpit {version}");
        require_observation(
            &observation,
            &executable,
            &[std::ffi::OsStr::new("--version")],
            &expected,
        )?;
        return Ok(ExitCode::SUCCESS);
    }
    for argument in ["--version", "--help"] {
        let mut command = Command::new(&executable);
        command.arg(argument);
        if argument == "--help" {
            command.stdout(Stdio::null());
        }
        let status = observation.status(command)?;
        if !status.success() {
            crate::ci_failure_record::record(
                if argument == "--version" {
                    "archive_version"
                } else {
                    "archive_help"
                },
                Some(target.rust_target),
                "command_failed",
                status.code(),
                &[],
                false,
            );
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

fn verify_intel_smoke_host(
    dist: &Path,
    observation: &ReleaseObservation,
) -> Result<String, Box<dyn Error>> {
    use std::ffi::OsStr;
    require_observation(observation, "uname", &[OsStr::new("-s")], "Darwin")?;
    require_observation(observation, "uname", &[OsStr::new("-m")], "x86_64")?;
    require_observation(
        observation,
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
    observation: &ReleaseObservation,
    program: impl AsRef<std::ffi::OsStr>,
    arguments: &[&std::ffi::OsStr],
    expected: &str,
) -> Result<(), Box<dyn Error>> {
    let program = program.as_ref();
    let mut command = Command::new(program);
    command.args(arguments);
    let output = observation.output(command)?;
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
    let root = std::env::current_dir()?.canonicalize()?;
    let expected = root
        .join("target/release-helper-build/release-helper")
        .join(basename);
    ensure!(
        executable.canonicalize()? == expected
            && !fs::symlink_metadata(&expected)?.file_type().is_symlink(),
        "release helper must run from the current lane build output"
    );
    let directory = root.join("tools");
    match fs::create_dir(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    ensure!(
        fs::symlink_metadata(&directory)?.file_type().is_dir()
            && directory.canonicalize()? == directory,
        "release helper tools must be a directory inside the workspace"
    );
    let mut staged = tempfile::NamedTempFile::new_in(&directory)?;
    let mut compiled =
        File::open(&executable).context("cannot open the compiled release helper")?;
    std::io::copy(&mut compiled, &mut staged)?;
    staged
        .as_file()
        .set_permissions(compiled.metadata()?.permissions())?;
    staged.flush()?;
    let digest = cockpit_release::manifest::sha256_file(staged.path())?;
    let mut sidecar = tempfile::NamedTempFile::new_in(&directory)?;
    writeln!(sidecar, "{digest}  {basename}")?;
    staged.persist(directory.join(basename))?;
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
    use super::{
        BuildArtifacts, ReleaseObservation, cockpit_cli_version, fs, require_cargo_inventory,
    };
    use serde_json::json;
    use std::{path::Path, process::Command};

    fn tracked_cargo_lock(root: &Path) -> anyhow::Result<Vec<u8>> {
        super::tracked_cargo_lock(root, &ReleaseObservation::new())
    }

    fn bind_sbom_at(
        root: &Path,
        artifacts: &BuildArtifacts,
    ) -> Result<(), Box<dyn std::error::Error>> {
        super::bind_sbom_at(root, artifacts, &ReleaseObservation::new())
    }

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn short_executable_observation_deadline_refuses_actual_git_probe() {
        let output = Command::new("git").arg("--version").output().unwrap();
        assert!(output.status.success());
        let expected = String::from_utf8(output.stdout).unwrap();
        super::require_observation(
            &ReleaseObservation::new(),
            "git",
            &[std::ffi::OsStr::new("--version")],
            expected.trim_end(),
        )
        .unwrap();
        cockpit_git::with_observation_deadline(std::time::Instant::now(), || {
            assert!(
                super::require_observation(
                    &ReleaseObservation::new(),
                    "git",
                    &[std::ffi::OsStr::new("--version")],
                    expected.trim_end()
                )
                .is_err()
            );
        });
    }

    #[test]
    fn official_build_sbom_rejects_unrelated_inventory_before_writing() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir(root.join("dist")).unwrap();
        fs::write(
            root.join("Cargo.lock"),
            r#"version = 4
[[package]]
name = "registry-crate"
version = "1.2.3"
source = "registry+https://github.com/rust-lang/crates.io-index"
[[package]]
name = "cockpit-cli"
version = "1.2.3"
"#,
        )
        .unwrap();
        git(root, &["init", "-q"]);
        git(root, &["add", "Cargo.lock"]);
        git(
            root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ],
        );
        let artifacts = BuildArtifacts::from_metadata(
            "x86_64-apple-darwin",
            br#"{"packages":[{"name":"cockpit-cli","version":"1.2.3"}]}"#,
        )
        .unwrap();
        let raw = root.join("dist/sbom-spdx-x86_64-apple-darwin.json");
        let destination = root.join(artifacts.dist_file("spdx.json"));

        for references in [
            vec![],
            vec!["pkg:cargo/cockpit-cli@1.2.3"],
            vec!["pkg:cargo/registry-crate@1.2.2"],
            vec!["pkg:npm/registry-crate@1.2.3"],
        ] {
            let raw_bytes = serde_json::to_vec(&json!({
                "spdxVersion": "SPDX-2.3",
                "SPDXID": "SPDXRef-DOCUMENT",
                "packages": references.iter().map(|locator| json!({
                    "externalRefs": [{"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl", "referenceLocator": locator}]
                })).collect::<Vec<_>>(),
                "files": [],
                "relationships": []
            })).unwrap();
            fs::write(&raw, &raw_bytes).unwrap();
            let error = bind_sbom_at(root, &artifacts).unwrap_err();
            assert!(
                error.to_string().contains(
                    "no Cargo package matching the tracked Cargo.lock registry inventory"
                ),
                "{error}"
            );
            assert_eq!(fs::read(&raw).unwrap(), raw_bytes);
            assert!(!destination.exists());
        }
    }

    #[test]
    fn official_build_sbom_accepts_cargo_purl_and_uses_exact_tracked_lock() {
        let lock = br#"version = 4
[[package]]
name = "toml"
version = "0.9.12+spec-1.1.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#;
        let sbom = br#"{"packages":[{"externalRefs":[{
            "referenceCategory":"PACKAGE-MANAGER",
            "referenceLocator":"pkg:cargo/toml@0.9.12%2Bspec-1.1.0",
            "referenceType":"purl"
        }]}]}"#;
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::write(root.join("Cargo.lock"), lock).unwrap();
        git(root, &["init", "-q"]);
        assert!(tracked_cargo_lock(root).is_err());
        git(root, &["add", "Cargo.lock"]);
        git(
            root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ],
        );
        require_cargo_inventory(&tracked_cargo_lock(root).unwrap(), sbom).unwrap();
        cockpit_git::with_observation_deadline(std::time::Instant::now(), || {
            assert!(
                tracked_cargo_lock(root).is_err(),
                "expired tracked-lock observation deadline"
            );
        });
        let nested = root.join("nested-export");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("Cargo.lock"), lock).unwrap();
        assert!(
            tracked_cargo_lock(&nested)
                .unwrap_err()
                .to_string()
                .contains("does not match the Git worktree root")
        );
        let linked_dir = tempfile::tempdir().unwrap();
        let linked = linked_dir.path().join("linked");
        git(
            root,
            &[
                "worktree",
                "add",
                "--detach",
                linked.to_str().unwrap(),
                "HEAD",
            ],
        );
        assert!(linked.join(".git").is_file());
        assert_eq!(tracked_cargo_lock(&linked).unwrap(), lock);
        fs::write(
            root.join("Cargo.lock"),
            std::str::from_utf8(lock).unwrap().replace("\n", "\r\n"),
        )
        .unwrap();
        assert_eq!(tracked_cargo_lock(root).unwrap(), lock);
        fs::write(root.join("Cargo.lock"), b"version = 4").unwrap();
        assert!(
            tracked_cargo_lock(root)
                .unwrap_err()
                .to_string()
                .contains("differs")
        );
        git(root, &["add", "Cargo.lock"]);
        assert!(
            tracked_cargo_lock(root)
                .unwrap_err()
                .to_string()
                .contains("differs")
        );
        require_cargo_inventory(b"version = 4", br#"{"packages":[]}"#).unwrap();
    }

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
