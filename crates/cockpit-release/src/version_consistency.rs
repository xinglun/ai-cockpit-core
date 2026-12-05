use std::{fs, path::Path, process::Command};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::error::ReleaseError;

const RELEASE_DISTRIBUTION_DOCS: [&str; 3] = [
    "docs/release/distribution.md",
    "docs/release/distribution.ja.md",
    "docs/release/distribution.zh-CN.md",
];
const ARCHITECTURE_RELEASE_DOCS: [&str; 3] = [
    "docs/architecture/release-distribution.md",
    "docs/architecture/release-distribution.ja.md",
    "docs/architecture/release-distribution.zh-CN.md",
];
const VERSIONING_DOCS: [&str; 3] = [
    "docs/architecture/versioning.md",
    "docs/architecture/versioning.ja.md",
    "docs/architecture/versioning.zh-CN.md",
];
const OPERATIONS_DOCS: [&str; 3] = [
    "docs/operations/README.md",
    "docs/operations/README.ja.md",
    "docs/operations/README.zh-CN.md",
];

#[derive(Debug, Deserialize)]
struct CargoMetadata {
    packages: Vec<CargoPackage>,
}

#[derive(Debug, Deserialize)]
struct CargoPackage {
    name: String,
    version: String,
    source: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PrereleaseCandidate {
    schema_version: u64,
    channel: String,
    candidate_version: String,
    stable_baseline_version: String,
    target: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VersionConsistencyReport {
    pub state: &'static str,
    pub version: String,
    pub tag: String,
    pub workspace_package_count: usize,
    pub checked_document_count: usize,
}

#[derive(Debug, Serialize)]
pub struct CandidateVersionReport {
    version: Option<String>,
    problems: Vec<String>,
}

pub fn validate_candidate_snapshot(
    repository: &Path,
    revision: &str,
    tag: &str,
) -> Result<CandidateVersionReport, ReleaseError> {
    let wanted = tag
        .strip_prefix('v')
        .filter(|version| is_plain_semantic_version(version))
        .ok_or_else(|| invalid("expected a canonical semantic version label"))?;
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
        return Err(invalid("cannot resolve candidate commit"));
    }
    let commit = String::from_utf8_lossy(&commit.stdout);
    let read = |path| -> Result<Option<Vec<u8>>, ReleaseError> {
        let output = Command::new("git")
            .current_dir(repository)
            .args(["show", &format!("{}:{path}", commit.trim())])
            .output()?;
        Ok(output.status.success().then_some(output.stdout))
    };
    let mut report = CandidateVersionReport {
        version: None,
        problems: Vec::new(),
    };
    let Some(manifest) = read("Cargo.toml")? else {
        report
            .problems
            .push("candidate has no workspace Cargo.toml to carry the software version".into());
        return Ok(report);
    };
    let parse = |content: &[u8], path| -> Result<toml::Value, ReleaseError> {
        let content =
            std::str::from_utf8(content).map_err(|error| invalid(format!("{path}: {error}")))?;
        toml::from_str(content).map_err(|error| invalid(format!("{path}: {error}")))
    };
    let manifest = parse(&manifest, "Cargo.toml")?;
    let Some(version) = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .filter(|version| !version.is_empty())
    else {
        report
            .problems
            .push("candidate Cargo.toml declares no [workspace.package] version".into());
        return Ok(report);
    };
    report.version = Some(version.into());
    if version != wanted {
        report.problems.push(format!("candidate software version is {version} but the target tag {tag} requires {wanted}; update the candidate version (and re-verify the affected checks) before tagging"));
    }
    if let Some(lock) = read("Cargo.lock")? {
        let lock = parse(&lock, "Cargo.lock")?;
        let packages = match lock.get("package") {
            Some(value) => value
                .as_array()
                .ok_or_else(|| invalid("Cargo.lock: package must be an array of tables"))?
                .as_slice(),
            None => &[],
        };
        let mut stale = std::collections::BTreeSet::new();
        for (index, package) in packages.iter().enumerate() {
            let field = |key| {
                package
                    .get(key)
                    .and_then(toml::Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        invalid(format!(
                            "Cargo.lock: package #{} requires a nonempty string {key}",
                            index + 1
                        ))
                    })
            };
            let name = field("name")?;
            let version = field("version")?;
            if name.starts_with("cockpit-") && version != wanted {
                stale.insert(name);
            }
        }
        if !stale.is_empty() {
            report.problems.push(format!(
                "Cargo.lock workspace packages not at {wanted}: {}",
                stale.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    Ok(report)
}

pub fn validate_source(repository: &Path) -> Result<VersionConsistencyReport, ReleaseError> {
    let repository = fs::canonicalize(repository)?;
    let metadata = cargo_metadata(&repository)?;
    let workspace_packages = metadata
        .packages
        .iter()
        .filter(|package| package.source.is_none())
        .collect::<Vec<_>>();
    let cockpit_cli = workspace_packages
        .iter()
        .filter(|package| package.name == "cockpit-cli")
        .collect::<Vec<_>>();
    if cockpit_cli.len() != 1 {
        return Err(invalid(format!(
            "cockpit-cli workspace package is ambiguous: found {} local packages",
            cockpit_cli.len()
        )));
    }
    let version = cockpit_cli[0].version.clone();
    let prerelease = if is_plain_semantic_version(&version) {
        if repository.join("docs/release/candidate.json").exists() {
            return Err(invalid(
                "stable workspace still has prerelease candidate metadata",
            ));
        }
        None
    } else if is_strict_release_candidate_version(&version) {
        let metadata: PrereleaseCandidate =
            serde_json::from_str(&read_document(&repository, "docs/release/candidate.json")?)?;
        let stable_version = Version::parse(&metadata.stable_baseline_version)
            .map_err(|error| invalid(format!("invalid stable baseline version: {error}")))?;
        let candidate_version = Version::parse(&version)
            .map_err(|error| invalid(format!("invalid candidate version: {error}")))?;
        if metadata.schema_version != 1
            || metadata.channel != "prerelease"
            || metadata.candidate_version != version
            || metadata.target != "aarch64-apple-darwin"
            || !is_plain_semantic_version(&metadata.stable_baseline_version)
            || stable_version >= candidate_version
        {
            return Err(invalid(
                "prerelease candidate metadata does not bind the workspace and stable baseline",
            ));
        }
        let comparison: serde_json::Value = serde_json::from_str(&read_document(
            &repository,
            "docs/reference/reference-comparison-metadata.json",
        )?)?;
        if comparison["workspaceCandidateVersion"] != version {
            return Err(invalid(
                "reference candidate version does not match the workspace",
            ));
        }
        Some(metadata)
    } else {
        return Err(invalid(format!(
            "workspace version is neither a plain semantic version nor a strict release candidate: {version}"
        )));
    };
    if let Some(package) = workspace_packages
        .iter()
        .find(|package| package.version != version)
    {
        return Err(invalid(format!(
            "workspace package {} has version {}, expected {}",
            package.name, package.version, version
        )));
    }

    let tag = format!("v{version}");
    let document_version = prerelease.as_ref().map_or(version.as_str(), |candidate| {
        candidate.stable_baseline_version.as_str()
    });
    let document_tag = format!("v{document_version}");
    let mut checked_document_count = 0;
    for path in RELEASE_DISTRIBUTION_DOCS {
        let text = read_document(&repository, path)?;
        require_contains(path, &text, &document_tag)?;
        require_contains(path, &text, &format!("ai-cockpit-{document_tag}-"))?;
        if prerelease.is_some() && text.contains(&tag) {
            return Err(invalid(format!(
                "{path} promotes a prerelease into the stable installation projection"
            )));
        }
        checked_document_count += 1;
    }
    for path in ARCHITECTURE_RELEASE_DOCS {
        let text = read_document(&repository, path)?;
        require_contains(path, &text, &document_tag)?;
        if !contains_any_case_insensitive(&text, &["baseline", "基线", "ベースライン"]) {
            return Err(invalid(format!(
                "{path} does not declare a release baseline"
            )));
        }
        checked_document_count += 1;
    }
    for path in VERSIONING_DOCS {
        let text = read_document(&repository, path)?;
        require_contains(path, &text, &version)?;
        if let Some(candidate) = prerelease.as_ref() {
            require_contains(
                path,
                &text,
                &format!("v{}", candidate.stable_baseline_version),
            )?;
            require_contains(path, &text, "prerelease")?;
        }
        checked_document_count += 1;
    }
    for path in OPERATIONS_DOCS {
        let text = read_document(&repository, path)?;
        require_contains(path, &text, "x86_64-unknown-linux-gnu")?;
        if contains_version_token(&text) {
            return Err(invalid(format!(
                "{path} hard-codes a release version in the current operations baseline"
            )));
        }
        checked_document_count += 1;
    }

    for path in RELEASE_DISTRIBUTION_DOCS
        .into_iter()
        .chain(ARCHITECTURE_RELEASE_DOCS)
    {
        let text = read_document(&repository, path)?;
        for line in text.lines().filter(|line| contains_baseline_marker(line)) {
            if !line.contains(&document_tag) || (prerelease.is_some() && line.contains(&tag)) {
                return Err(invalid(format!(
                    "{path} has a stale current baseline: {line}"
                )));
            }
        }
    }

    Ok(VersionConsistencyReport {
        state: "passed",
        version,
        tag,
        workspace_package_count: workspace_packages.len(),
        checked_document_count,
    })
}

pub fn validate_public_release(
    repo: &Path,
    repository: &str,
    tag: &str,
) -> Result<(), ReleaseError> {
    let report = validate_source(repo)?;
    validate_release_workflow(repo)?;
    if !repository
        .split_once('/')
        .is_some_and(|(owner, name)| !owner.is_empty() && !name.is_empty() && !name.contains('/'))
    {
        return Err(invalid(
            "--repository OWNER/REPOSITORY is required for post-release checks",
        ));
    }
    if tag != report.tag {
        return Err(invalid(format!(
            "post-release tag {tag} does not match workspace {}",
            report.tag
        )));
    }

    let release = read_public_json(
        repo,
        [
            "release",
            "view",
            tag,
            "--repo",
            repository,
            "--json",
            "tagName,isDraft,isPrerelease",
        ],
        "public Release is unavailable",
    )?;
    validate_public_release_status(&release, tag)?;

    let manifest = read_public_json(
        repo,
        [
            "release",
            "download",
            tag,
            "--repo",
            repository,
            "--pattern",
            "release-manifest.json",
            "--output",
            "-",
        ],
        "public release manifest is unavailable",
    )?;
    validate_public_manifest(&manifest, &report.version, tag)
}

fn read_public_json<const N: usize>(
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

fn validate_public_release_status(
    release: &serde_json::Value,
    tag: &str,
) -> Result<(), ReleaseError> {
    if release["tagName"].as_str() != Some(tag)
        || release["isDraft"].as_bool() != Some(false)
        || release["isPrerelease"].as_bool() != Some(false)
    {
        return Err(invalid("public Release is not stable"));
    }
    Ok(())
}

fn validate_public_manifest(
    manifest: &serde_json::Value,
    version: &str,
    tag: &str,
) -> Result<(), ReleaseError> {
    if manifest["schemaVersion"].as_u64() == Some(2) {
        let release: crate::manifest::ReleaseManifest = serde_json::from_value(manifest.clone())?;
        if release.version != version || release.tag != tag {
            return Err(invalid("public manifest version or target matrix drifted"));
        }
        return release.validate();
    }
    if manifest.get("schemaVersion").is_some() && manifest["schemaVersion"].as_u64() != Some(1) {
        return Err(invalid("unsupported public release manifest schema"));
    }
    let artifacts = match &manifest["artifacts"] {
        serde_json::Value::Array(artifacts) => artifacts.iter().collect::<Vec<_>>(),
        serde_json::Value::Object(artifacts) => artifacts.values().collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    if manifest["version"].as_str() != Some(version)
        || manifest["tag"].as_str() != Some(tag)
        || artifacts.len() != 4
    {
        return Err(invalid("public manifest version or target matrix drifted"));
    }

    let prefix = format!("ai-cockpit-v{version}-");
    if !artifacts.iter().all(|asset| {
        ["archive", "sbom"].iter().all(|kind| {
            asset[*kind]["filename"]
                .as_str()
                .is_some_and(|name| name.starts_with(&prefix))
        })
    }) {
        return Err(invalid(
            "public asset names are not bound to workspace version",
        ));
    }
    Ok(())
}

pub fn validate_local_source_gate(repository: &Path) -> Result<(String, String), ReleaseError> {
    let report = validate_source(repository)?;
    validate_release_workflow(repository)?;
    Ok((
        report.version,
        validate_generated_region_versions(repository)?,
    ))
}

fn validate_release_workflow(repository: &Path) -> Result<(), ReleaseError> {
    let workflow_path = ".github/workflows/release.yml";
    if !repository.join(workflow_path).is_file() {
        return Err(invalid(format!(
            "required current-version document is missing: {workflow_path}"
        )));
    }
    let workflow = read_document(repository, workflow_path)?;
    for (job, invocation) in [
        (
            "source_quality",
            "target/release/ai-cockpit __release-source-quality-preflight workspace-versions",
        ),
        (
            "post_release_version_consistency",
            r#"run: '"$RUNNER_TEMP/release-version-evidence-writer/release/cockpit-ci-release-close" verify-version'"#,
        ),
    ] {
        if !crate::workflow_targets::job_body(&workflow, job)
            .iter()
            .any(|line| line.trim() == invocation)
        {
            return Err(invalid(format!(
                "{workflow_path}: {job} does not invoke {invocation}"
            )));
        }
    }
    Ok(())
}

pub fn validate_generated_region_versions(repository: &Path) -> Result<String, ReleaseError> {
    let manifest = read_document(repository, "Cargo.toml")?;
    let source: toml::Value = toml::from_str(&manifest)
        .map_err(|error| invalid(format!("invalid Cargo.toml: {error}")))?;
    let version = source
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid("Cargo.toml declares no [workspace.package] version"))?;
    let expected = format!("- Runtime: `{version}`");
    for document in [
        "docs/reference/commands.md",
        "docs/reference/commands.zh-CN.md",
        "docs/reference/commands.ja.md",
    ] {
        if !repository.join(document).is_file() {
            return Err(invalid(format!("missing generated reference: {document}")));
        }
        let text = read_document(repository, document)?;
        let regions = text
            .split_terminator('\n')
            .filter(|line| line.starts_with("<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN "))
            .count();
        if regions == 0 {
            return Err(invalid(format!(
                "{document} has no generated interface regions"
            )));
        }
        let stamps: Vec<_> = text
            .split_terminator('\n')
            .filter(|line| line.starts_with("- Runtime: `"))
            .collect();
        if stamps.len() != regions {
            return Err(invalid(format!(
                "{document} has {regions} generated regions but {} Runtime version lines",
                stamps.len()
            )));
        }
        if let Some(stale) = stamps.into_iter().find(|stamp| *stamp != expected) {
            return Err(invalid(format!(
                "{document} has a generated region whose Runtime version is not {version}: {stale}"
            )));
        }
    }
    Ok(version.to_owned())
}

fn cargo_metadata(repository: &Path) -> Result<CargoMetadata, ReleaseError> {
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

fn read_document(repository: &Path, relative: &str) -> Result<String, ReleaseError> {
    fs::read_to_string(repository.join(relative)).map_err(ReleaseError::from)
}

fn require_contains(path: &str, text: &str, expected: &str) -> Result<(), ReleaseError> {
    if text.contains(expected) {
        Ok(())
    } else {
        Err(invalid(format!(
            "{path} does not contain current value: {expected}"
        )))
    }
}

fn contains_any_case_insensitive(text: &str, needles: &[&str]) -> bool {
    let lowered = text.to_lowercase();
    needles
        .iter()
        .any(|needle| lowered.contains(&needle.to_lowercase()))
}

fn contains_baseline_marker(line: &str) -> bool {
    contains_any_case_insensitive(
        line,
        &[
            "current installation baseline",
            "current immutable public baseline",
            "現在の installation baseline",
            "現在の immutable public baseline",
            "当前安装基线",
            "当前不可变公开基线",
        ],
    )
}

fn contains_version_token(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'v' {
            continue;
        }
        let mut cursor = index + 1;
        for component in 0..3 {
            let start = cursor;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor == start {
                break;
            }
            if component < 2 {
                if bytes.get(cursor) != Some(&b'.') {
                    break;
                }
                cursor += 1;
            } else {
                return true;
            }
        }
    }
    false
}

fn is_plain_semantic_version(value: &str) -> bool {
    let components = value.split('.').collect::<Vec<_>>();
    components.len() == 3
        && components.iter().all(|component| {
            !component.is_empty() && component.bytes().all(|byte| byte.is_ascii_digit())
        })
}

fn is_strict_release_candidate_version(value: &str) -> bool {
    let Ok(version) = Version::parse(value) else {
        return false;
    };
    if version.to_string() != value || !version.build.is_empty() {
        return false;
    }
    let parts = version.pre.as_str().split('.').collect::<Vec<_>>();
    matches!(parts.as_slice(), ["rc", sequence] if !sequence.is_empty() && sequence.bytes().all(|byte| byte.is_ascii_digit()))
}

fn invalid(message: impl Into<String>) -> ReleaseError {
    ReleaseError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::{
        contains_version_token, is_plain_semantic_version, validate_public_manifest,
        validate_public_release_status,
    };
    use serde_json::json;

    #[test]
    fn public_release_requires_the_expected_stable_tag() {
        let stable = json!({"tagName": "v1.2.3", "isDraft": false, "isPrerelease": false});
        assert!(validate_public_release_status(&stable, "v1.2.3").is_ok());
        for (key, value) in [
            ("tagName", json!("v1.2.4")),
            ("isDraft", json!(true)),
            ("isPrerelease", json!(true)),
            ("isDraft", json!(null)),
        ] {
            let mut release = stable.clone();
            release[key] = value;
            assert!(validate_public_release_status(&release, "v1.2.3").is_err());
        }
    }

    #[test]
    fn public_manifest_requires_workspace_identity_and_four_matching_asset_pairs() {
        let artifact = json!({
            "archive": {"filename": "ai-cockpit-v1.2.3-target.tar.gz"},
            "sbom": {"filename": "ai-cockpit-v1.2.3-target.spdx.json"}
        });
        let manifest = json!({"version": "1.2.3", "tag": "v1.2.3", "artifacts": vec![artifact; 4]});
        assert!(validate_public_manifest(&manifest, "1.2.3", "v1.2.3").is_ok());
        for (key, value) in [
            ("version", json!("1.2.4")),
            ("tag", json!("v1.2.4")),
            ("artifacts", json!([])),
        ] {
            let mut changed = manifest.clone();
            changed[key] = value;
            assert!(validate_public_manifest(&changed, "1.2.3", "v1.2.3").is_err());
        }
        for kind in ["archive", "sbom"] {
            let mut changed = manifest.clone();
            changed["artifacts"][3][kind]["filename"] = json!("ai-cockpit-v1.2.4-target");
            assert!(validate_public_manifest(&changed, "1.2.3", "v1.2.3").is_err());
        }
    }

    #[test]
    fn public_schema_two_manifest_requires_architecture_bound_intel_asset() {
        let source = include_str!("../../../tests/release/fixtures/manifest-valid.json");
        let mut manifest: serde_json::Value = serde_json::from_str(source).unwrap();
        manifest["schemaVersion"] = json!(2);
        assert!(validate_public_manifest(&manifest, "0.1.0", "v0.1.0").is_err());
        let mut intel = manifest["artifacts"][0].clone();
        let archive = "ai-cockpit-v0.1.0-x86_64-apple-darwin.tar.gz";
        intel["target"] = json!("x86_64-apple-darwin");
        intel["runnerImage"] = json!("macos-15-intel");
        intel["architecture"] = json!("x86_64");
        intel["archive"]["filename"] = json!(archive);
        intel["sbom"]["filename"] = json!("ai-cockpit-v0.1.0-x86_64-apple-darwin.spdx.json");
        intel["provenanceSubject"] = json!(archive);
        manifest["artifacts"]
            .as_array_mut()
            .unwrap()
            .insert(2, intel);
        assert!(validate_public_manifest(&manifest, "0.1.0", "v0.1.0").is_ok());
        manifest["artifacts"][2]["runnerImage"] = json!("macos-15");
        assert!(validate_public_manifest(&manifest, "0.1.0", "v0.1.0").is_err());
    }

    #[test]
    fn detects_semantic_version_tokens_in_operations_text() {
        assert!(contains_version_token(
            "install v1.2.3 from the public Release"
        ));
        assert!(contains_version_token(
            "v1.2.3.4 is still detected as a release token"
        ));
        assert!(!contains_version_token("the current baseline is immutable"));
    }

    #[test]
    fn accepts_only_plain_three_component_versions() {
        assert!(is_plain_semantic_version("0.2.105"));
        assert!(!is_plain_semantic_version("0.2.105-alpha"));
        assert!(!is_plain_semantic_version("0.2"));
    }
}
