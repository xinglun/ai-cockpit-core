use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::Context;
use clap::Args;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) source_repository: PathBuf,
    #[arg(long)]
    pub(crate) source_before_status: String,
    #[arg(long)]
    pub(crate) source_before_manifest: PathBuf,
    #[arg(long)]
    pub(crate) source_output: PathBuf,
    #[arg(long)]
    pub(crate) source_repository_id: String,
    #[arg(long, default_value = "")]
    pub(crate) source_ai_digest: String,
    #[arg(long)]
    pub(crate) source_scanner: PathBuf,
    #[arg(long)]
    pub(crate) run_root: PathBuf,
    #[arg(long)]
    pub(crate) home_root: PathBuf,
    #[arg(long)]
    pub(crate) xdg_root: PathBuf,
    #[arg(long)]
    pub(crate) tmp_root: PathBuf,
    #[arg(long)]
    pub(crate) cargo_root: PathBuf,
    #[arg(long)]
    pub(crate) manifest_scanner: PathBuf,
    #[arg(long)]
    pub(crate) containment_scanner: PathBuf,
    #[arg(long)]
    pub(crate) adopter_repository: String,
    #[arg(long)]
    pub(crate) repository_identity: PathBuf,
    #[arg(long)]
    pub(crate) output: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RootRecord<'a> {
    classification: &'a str,
    allowed_writes: bool,
    allowed_prefixes: &'a [&'a str],
    before_digest: String,
    after_digest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    unchanged: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    symlink_targets_contained: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceManifestRecord {
    format: &'static str,
    before_digest: String,
    after_digest: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IsolationReport<'a> {
    schema_version: u8,
    source_repository: &'a str,
    source_repository_id: &'a str,
    source_ai_digest: Option<&'a str>,
    source_before_status: &'a str,
    source_after_status: &'a str,
    source_manifest: SourceManifestRecord,
    source_unchanged: bool,
    adopter_repository: &'a str,
    repository_id: &'a str,
    repository_isolation: bool,
    roots: IsolationRoots,
    release_published: bool,
}

#[derive(Serialize)]
struct IsolationRoots {
    #[serde(rename = "HOME")]
    home: RootRecord<'static>,
    #[serde(rename = "XDG_CONFIG_HOME")]
    xdg_config_home: RootRecord<'static>,
    #[serde(rename = "TMPDIR")]
    tmpdir: RootRecord<'static>,
    #[serde(rename = "CARGO_HOME")]
    cargo_home: RootRecord<'static>,
}

fn failure(message: &str) -> u8 {
    eprintln!("adopter upgrade acceptance failed: {message}");
    1
}

fn command_status(mut command: Command) -> Result<u8, Box<dyn std::error::Error>> {
    Ok(crate::isolation_fallback::status_code(
        crate::adopter_platform::status(&mut command)?,
    ))
}

pub(crate) fn source_status(
    root: &Path,
    for_install: bool,
) -> Result<(String, u8), Box<dyn std::error::Error>> {
    let mut git = Command::new("git");
    if for_install {
        git.env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["-c", "core.fsmonitor=false"]);
    }
    let output = crate::adopter_platform::output(
        git.arg("-C").arg(root).args(["status", "--porcelain=v1"]),
    )?;
    if !output.status.success() {
        use std::io::Write;
        std::io::stderr().lock().write_all(&output.stderr)?;
        return Ok((
            String::new(),
            output
                .status
                .code()
                .and_then(|code| u8::try_from(code).ok())
                .unwrap_or(1),
        ));
    }
    let status = String::from_utf8_lossy(&output.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_owned();
    Ok((status, 0))
}

fn digest(path: &PathBuf) -> Result<String, std::io::Error> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hasher.update(&buffer[..length]);
    }
    Ok(format!("sha256:{}", hex::encode(hasher.finalize())))
}

fn same_file_contents(left: &PathBuf, right: &PathBuf) -> bool {
    let (Ok(mut left), Ok(mut right)) = (File::open(left), File::open(right)) else {
        return false;
    };
    let mut left_buffer = [0; 64 * 1024];
    let mut right_buffer = [0; 64 * 1024];
    loop {
        let left_length = match left.read(&mut left_buffer) {
            Ok(length) => length,
            Err(_) => return false,
        };
        let right_length = match right.read(&mut right_buffer) {
            Ok(length) => length,
            Err(_) => return false,
        };
        if left_length != right_length || left_buffer[..left_length] != right_buffer[..right_length]
        {
            return false;
        }
        if left_length == 0 {
            return true;
        }
    }
}

fn root_manifest(
    scanner: &PathBuf,
    root: &PathBuf,
    output: &PathBuf,
) -> Result<u8, Box<dyn std::error::Error>> {
    let mut command = Command::new(scanner);
    command
        .args(["isolation-manifest", "--root"])
        .arg(root)
        .arg("--output")
        .arg(output);
    command_status(command)
}

fn source_manifest(
    scanner: &Path,
    root: &Path,
    source_output: &Path,
    manifest: &Path,
) -> Result<u8, Box<dyn std::error::Error>> {
    crate::isolation_fallback::run_code(root, scanner, Some(source_output), Some(manifest), None)
}

fn contained(root: &Path, manifest: &Path, scanner: &Path) -> bool {
    match crate::isolation_fallback::run_code(root, scanner, None, None, Some(manifest)) {
        Ok(status) => status == 0,
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            false
        }
    }
}

fn root_record(
    classification: &'static str,
    allowed_writes: bool,
    allowed_prefixes: &'static [&'static str],
    before: &PathBuf,
    after: &PathBuf,
    unchanged: Option<bool>,
    symlink_targets_contained: Option<bool>,
) -> Result<RootRecord<'static>, std::io::Error> {
    Ok(RootRecord {
        classification,
        allowed_writes,
        allowed_prefixes,
        before_digest: digest(before)?,
        after_digest: digest(after)?,
        unchanged,
        symlink_targets_contained,
    })
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode, Box<dyn std::error::Error>> {
    run_with_source_state(inputs, None, || Ok(None)).map(ExitCode::from)
}

pub(crate) fn source_project_digest(root: &Path) -> anyhow::Result<Option<String>> {
    use std::io::ErrorKind;
    let ai = root.join(".ai");
    match fs::symlink_metadata(&ai) {
        Ok(metadata) => {
            anyhow::ensure!(metadata.is_dir(), "source .ai must be a regular directory")
        }
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    match fs::symlink_metadata(ai.join("project.json")) {
        Ok(metadata) => {
            anyhow::ensure!(
                metadata.is_file(),
                "source repository project record must be a regular file"
            );
            Ok(Some(
                cockpit_repository::read_install_source_project_digest(root)
                    .context("read the original source project record")?
                    .to_string(),
            ))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            for entry in fs::read_dir(&ai)? {
                let entry = entry?;
                anyhow::ensure!(
                    entry.file_name() == "README.md" && entry.file_type()?.is_file(),
                    "source repository has governance state but .ai/project.json is missing"
                );
            }
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn acceptance_source_repository_id(root: &Path) -> anyhow::Result<String> {
    let digest = source_project_digest(root)?;
    let id = if digest.is_some() {
        let project: Value = serde_json::from_slice(&fs::read(root.join(".ai/project.json"))?)?;
        project["repositoryId"]
            .as_str()
            .filter(|id| crate::staged_attempt_validation::prefixed_digest(id))
            .context("source repositoryId is missing or malformed")?
            .to_owned()
    } else {
        cockpit_repository::repository_id(root).to_string()
    };
    anyhow::ensure!(
        source_project_digest(root)? == digest,
        "source project record changed while its identity was read"
    );
    Ok(id)
}

#[derive(PartialEq, Eq)]
pub(crate) struct InstallSourceObservation {
    revision: String,
    directory_identity: String,
    project_digest: Option<String>,
    ai_present: bool,
}

impl InstallSourceObservation {
    pub(crate) fn capture(root: &Path) -> anyhow::Result<Self> {
        let directory_identity = crate::adopter_cleanup::directory_identity(root)?;
        let output = crate::adopter_platform::output(
            Command::new("git")
                .arg("-C")
                .arg(root)
                .env("GIT_OPTIONAL_LOCKS", "0")
                .env("GIT_NO_LAZY_FETCH", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .args(["rev-parse", "HEAD^{commit}"]),
        )?;
        anyhow::ensure!(
            output.status.success(),
            "cannot observe the original source checkout commit"
        );
        let revision = String::from_utf8(output.stdout)?
            .trim_end_matches(['\r', '\n'])
            .to_owned();
        anyhow::ensure!(
            matches!(revision.len(), 40 | 64)
                && revision.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "original source checkout did not resolve to a full commit ID"
        );
        let ai_present = root.join(".ai").is_dir();
        let project_digest = source_project_digest(root)?;
        anyhow::ensure!(
            crate::adopter_cleanup::directory_identity(root)? == directory_identity,
            "original source checkout changed while its identity was read"
        );
        Ok(Self {
            revision,
            directory_identity,
            project_digest,
            ai_present,
        })
    }

    pub(crate) fn require_release_revision(&self, expected: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.revision == expected,
            "original source checkout commit differs from the prepared release source"
        );
        Ok(())
    }

    pub(crate) fn require_current(&self, root: &Path) -> anyhow::Result<()> {
        anyhow::ensure!(
            *self == Self::capture(root)?,
            "original source checkout identity, commit, or project record changed"
        );
        Ok(())
    }
}

pub(crate) fn run_install(
    inputs: Inputs,
    source_before: &InstallSourceObservation,
    verify_original_source: impl FnOnce() -> anyhow::Result<Option<serde_json::Value>>,
) -> Result<u8, Box<dyn std::error::Error>> {
    run_with_source_state(inputs, Some(source_before), verify_original_source)
}

fn run_with_source_state(
    inputs: Inputs,
    source_before: Option<&InstallSourceObservation>,
    verify_original_source: impl FnOnce() -> anyhow::Result<Option<serde_json::Value>>,
) -> Result<u8, Box<dyn std::error::Error>> {
    let reject = |message: &'static str| -> Result<u8, Box<dyn std::error::Error>> {
        if source_before.is_some() {
            Err(message.into())
        } else {
            Ok(failure(message))
        }
    };
    let source_after = inputs.run_root.join("source-after.manifest");
    let home_before = inputs.run_root.join("home-before.manifest");
    let home_after = inputs.run_root.join("home-after.manifest");
    let xdg_before = inputs.run_root.join("xdg-before.manifest");
    let xdg_after = inputs.run_root.join("xdg-after.manifest");
    let tmp_before = inputs.run_root.join("tmp-before.manifest");
    let tmp_after = inputs.run_root.join("tmp-after.manifest");
    let cargo_before = inputs.run_root.join("cargo-before.manifest");
    let cargo_after = inputs.run_root.join("cargo-after.manifest");

    if let Some(source_before) = source_before {
        source_before.require_current(&inputs.source_repository)?;
    }
    let (source_after_status, status) =
        source_status(&inputs.source_repository, source_before.is_some())?;
    if status != 0 {
        return Ok(status);
    }
    let status = source_manifest(
        &inputs.source_scanner,
        &inputs.source_repository,
        &inputs.source_output,
        &source_after,
    )?;
    if status != 0 {
        return Ok(status);
    }
    if let Some(source_before) = source_before {
        source_before.require_current(&inputs.source_repository)?;
    }
    for (root, manifest) in [
        (&inputs.home_root, &home_after),
        (&inputs.xdg_root, &xdg_after),
        (&inputs.tmp_root, &tmp_after),
        (&inputs.cargo_root, &cargo_after),
    ] {
        crate::adopter_install_acceptance::checkpoint()?;
        let status = root_manifest(&inputs.manifest_scanner, root, manifest)?;
        if status != 0 {
            return Ok(status);
        }
    }

    let home_unchanged = same_file_contents(&home_before, &home_after);
    let xdg_unchanged = same_file_contents(&xdg_before, &xdg_after);
    if inputs.source_before_status != source_after_status {
        return reject(if source_before.is_some() {
            "acceptance modified the source checkout"
        } else {
            "acceptance modified source checkout"
        });
    }
    if !same_file_contents(&inputs.source_before_manifest, &source_after) {
        return reject("acceptance modified tracked source or source .ai contents");
    }
    for (root, manifest, message) in [
        (
            &inputs.tmp_root,
            &tmp_before,
            "isolated TMPDIR contains an escaping symlink target before Runtime execution",
        ),
        (
            &inputs.tmp_root,
            &tmp_after,
            "isolated TMPDIR contains an escaping symlink target after Runtime execution",
        ),
        (
            &inputs.cargo_root,
            &cargo_before,
            "isolated CARGO_HOME contains an escaping symlink target before Runtime execution",
        ),
        (
            &inputs.cargo_root,
            &cargo_after,
            "isolated CARGO_HOME contains an escaping symlink target after Runtime execution",
        ),
    ] {
        crate::adopter_install_acceptance::checkpoint()?;
        if !contained(root, manifest, &inputs.containment_scanner) {
            return reject(message);
        }
    }
    if let Some(source) = source_before {
        source.require_current(&inputs.source_repository)?;
    }
    if source_before.is_none() && (!home_unchanged || !xdg_unchanged) {
        return reject("acceptance escaped isolated HOME/XDG");
    }

    let identity: Value =
        serde_json::from_slice(&fs::read(&inputs.repository_identity).with_context(|| {
            format!(
                "read adopter repository identity {}",
                inputs.repository_identity.display()
            )
        })?)?;
    let repository_id = identity
        .get("repositoryId")
        .and_then(Value::as_str)
        .ok_or("adopter repository identity is missing or malformed")?;
    let source_before_digest = digest(&inputs.source_before_manifest).with_context(|| {
        format!(
            "read source before manifest {}",
            inputs.source_before_manifest.display()
        )
    })?;
    let source_after_digest = digest(&source_after)
        .with_context(|| format!("read source after manifest {}", source_after.display()))?;
    let source_unchanged = inputs.source_before_status == source_after_status
        && source_before_digest == source_after_digest;
    let source_repository = inputs.source_repository.to_string_lossy().into_owned();

    let output_manifests = inputs.output.join("isolation-manifests");
    fs::create_dir_all(&output_manifests).with_context(|| {
        format!(
            "create isolation manifest directory {}",
            output_manifests.display()
        )
    })?;
    for (name, manifest) in [
        ("source-before", &inputs.source_before_manifest),
        ("source-after", &source_after),
        ("home-before", &home_before),
        ("home-after", &home_after),
        ("xdg-before", &xdg_before),
        ("xdg-after", &xdg_after),
        ("tmp-before", &tmp_before),
        ("tmp-after", &tmp_after),
        ("cargo-before", &cargo_before),
        ("cargo-after", &cargo_after),
    ] {
        let destination = output_manifests.join(format!("{name}.manifest"));
        fs::copy(manifest, &destination).with_context(|| {
            format!(
                "copy isolation manifest {} to {}",
                manifest.display(),
                destination.display()
            )
        })?;
    }
    let report = IsolationReport {
        schema_version: 2,
        source_repository: &source_repository,
        source_repository_id: &inputs.source_repository_id,
        source_ai_digest: (!inputs.source_ai_digest.is_empty())
            .then_some(inputs.source_ai_digest.as_str()),
        source_before_status: &inputs.source_before_status,
        source_after_status: &source_after_status,
        source_manifest: SourceManifestRecord {
            format: "typed-jsonl",
            before_digest: source_before_digest,
            after_digest: source_after_digest,
        },
        source_unchanged,
        adopter_repository: &inputs.adopter_repository,
        repository_id,
        repository_isolation: inputs.adopter_repository != source_repository,
        roots: IsolationRoots {
            home: root_record(
                "global-config",
                false,
                &[],
                &home_before,
                &home_after,
                Some(home_unchanged),
                None,
            )?,
            xdg_config_home: root_record(
                "global-config",
                false,
                &[],
                &xdg_before,
                &xdg_after,
                Some(xdg_unchanged),
                None,
            )?,
            tmpdir: root_record(
                "runtime-temporary",
                true,
                &["<TMPDIR>/**"],
                &tmp_before,
                &tmp_after,
                None,
                Some(true),
            )?,
            cargo_home: root_record(
                "dependency-cache",
                true,
                &["<CARGO_HOME>/**"],
                &cargo_before,
                &cargo_after,
                None,
                Some(true),
            )?,
        },
        release_published: true,
    };
    let report_path = inputs.output.join("isolation.json");
    let mut proof = serde_json::to_value(&report)?;
    let valid = proof["schemaVersion"] == 2
        && proof["sourceUnchanged"] == true
        && proof["roots"]["HOME"]["unchanged"] == true
        && proof["roots"]["XDG_CONFIG_HOME"]["unchanged"] == true
        && proof["roots"]["HOME"]["allowedPrefixes"] == serde_json::json!([])
        && proof["roots"]["XDG_CONFIG_HOME"]["allowedPrefixes"] == serde_json::json!([])
        && proof["roots"]["TMPDIR"]["allowedWrites"] == true
        && proof["roots"]["TMPDIR"]["allowedPrefixes"] == serde_json::json!(["<TMPDIR>/**"])
        && proof["roots"]["CARGO_HOME"]["allowedWrites"] == true
        && proof["roots"]["CARGO_HOME"]["allowedPrefixes"]
            == serde_json::json!(["<CARGO_HOME>/**"])
        && proof["repositoryIsolation"] == true;
    let mut report_bytes = if source_before.is_some() {
        let fields = proof
            .as_object_mut()
            .context("isolation report must be an object")?;
        for key in [
            "sourceRepositoryId",
            "sourceAiDigest",
            "repositoryId",
            "releasePublished",
        ] {
            fields.remove(key);
        }
        let state = if source_before.is_some_and(|source| source.ai_present) {
            "present"
        } else {
            "absent"
        };
        fields.insert("sourceAiState".into(), serde_json::json!(state));
        if valid
            && let Some(original) = verify_original_source()
                .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?
        {
            fields.insert("originalUncSource".into(), original);
        }
        serde_json::to_vec_pretty(&proof)?
    } else {
        serde_json::to_vec(&report)?
    };
    report_bytes.push(b'\n');
    fs::write(&report_path, report_bytes)
        .with_context(|| format!("write isolation report {}", report_path.display()))?;
    if !valid {
        return reject("isolation proof failed");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_source_observation_rejects_partial_and_detects_attachment_change() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let git = |arguments: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        git(&["init", "--quiet"]);
        fs::create_dir(root.join(".ai")).unwrap();
        fs::write(root.join(".ai/README.md"), b"clean source\n").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "clean source",
        ]);
        let original = InstallSourceObservation::capture(&root).unwrap();
        assert!(original.ai_present);
        assert_eq!(original.project_digest, None);
        original.require_current(&root).unwrap();
        assert_eq!(
            acceptance_source_repository_id(&root).unwrap(),
            cockpit_repository::repository_id(&root).to_string()
        );
        let project = root.join(".ai/project.json");
        assert!(!project.exists());
        let partial = root.join(".ai/cockpit.toml");
        fs::write(&partial, b"partial governance state").unwrap();
        assert!(acceptance_source_repository_id(&root).is_err());
        fs::remove_file(partial).unwrap();
        let attached_id = format!("sha256:{}", "a".repeat(64));
        fs::write(
            &project,
            serde_json::to_vec(&serde_json::json!({"repositoryId": attached_id})).unwrap(),
        )
        .unwrap();
        assert_eq!(acceptance_source_repository_id(&root).unwrap(), attached_id);
        assert!(original.require_current(&root).is_err());
        fs::remove_file(&project).unwrap();
        original.require_current(&root).unwrap();
        fs::create_dir(&project).unwrap();
        assert!(acceptance_source_repository_id(&root).is_err());
    }

    #[test]
    fn install_source_observation_detects_commit_and_project_changes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let git = |arguments: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(arguments)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "--quiet"]);
        git(&["config", "user.name", "Install Observation Fixture"]);
        git(&["config", "user.email", "fixture@example.invalid"]);
        fs::create_dir(root.join(".ai")).unwrap();
        let project = root.join(".ai/project.json");
        fs::write(&project, b"{}").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "record original fixture project"]);

        let original = InstallSourceObservation::capture(&root).unwrap();
        original
            .require_release_revision(&git(&["rev-parse", "HEAD"]))
            .unwrap();
        original.require_current(&root).unwrap();
        fs::write(&project, b"{ }").unwrap();
        assert!(original.require_current(&root).is_err());
        fs::write(&project, b"{}").unwrap();
        original.require_current(&root).unwrap();

        git(&[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "advance fixture commit",
        ]);
        assert!(original.require_current(&root).is_err());
    }
}
