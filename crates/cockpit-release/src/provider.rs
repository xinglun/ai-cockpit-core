use std::{collections::BTreeMap, fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::{error::ReleaseError, manifest::ReleaseManifest};

#[derive(Debug, Deserialize)]
struct ProviderRelease {
    id: u64,
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<ProviderAsset>,
}

#[derive(Debug, Deserialize)]
struct ProviderAsset {
    name: String,
    digest: Option<String>,
    size: u64,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderReuseReceipt {
    pub state: String,
    pub provider_release_id: u64,
    pub tag: String,
    pub commit: String,
    pub asset_count: usize,
}

#[derive(Debug, Eq, PartialEq)]
pub struct VerifiedSelectedRelease {
    pub(crate) provider_release_id: u64,
    pub(crate) tag: String,
    pub(crate) commit: String,
    pub(crate) target: String,
    pub(crate) files: BTreeMap<String, crate::manifest::FileRecord>,
}

pub fn verify_existing_selected_release(
    manifest_path: &Path,
    dist: &Path,
    release_json_path: &Path,
    tag_commit: &str,
    expected_target: &str,
) -> Result<VerifiedSelectedRelease, ReleaseError> {
    let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest_path)?)?;
    if !manifest.is_selected_target() || manifest.artifacts()[0].target != expected_target {
        return Err(ReleaseError::Invalid(
            "selected distribution does not match the expected target".into(),
        ));
    }
    let (provider_release_id, files) =
        verify_exact_distribution(&manifest, dist, release_json_path, tag_commit)?;
    Ok(VerifiedSelectedRelease {
        provider_release_id,
        tag: manifest.tag,
        commit: manifest.commit,
        target: expected_target.to_owned(),
        files,
    })
}

pub fn verify_existing_release(
    manifest_path: &Path,
    dist: &Path,
    release_json_path: &Path,
    tag_commit: &str,
) -> Result<ProviderReuseReceipt, ReleaseError> {
    let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest_path)?)?;
    if manifest.is_selected_target() {
        return Err(ReleaseError::Invalid(
            "single-platform staging manifests are not enabled for provider publication or reuse"
                .into(),
        ));
    }
    let (provider_release_id, files) =
        verify_exact_distribution(&manifest, dist, release_json_path, tag_commit)?;
    Ok(ProviderReuseReceipt {
        state: "reused".into(),
        provider_release_id,
        tag: manifest.tag,
        commit: manifest.commit,
        asset_count: files.len(),
    })
}

pub fn verify_published_release_files(
    release_json_path: &Path,
    tag: &str,
    files: &[crate::manifest::FileRecord],
) -> Result<(), ReleaseError> {
    let provider = read_published_release(release_json_path, tag)?;
    for file in files {
        let mut matching = provider
            .assets
            .iter()
            .filter(|asset| asset.name == file.filename);
        let Some(asset) = matching.next() else {
            return Err(ReleaseError::Invalid(format!(
                "provider Release is missing asset {}",
                file.filename
            )));
        };
        if matching.next().is_some()
            || asset.size != file.bytes
            || asset
                .digest
                .as_deref()
                .and_then(|value| value.strip_prefix("sha256:"))
                .is_none_or(|digest| !digest.eq_ignore_ascii_case(&file.sha256))
        {
            return Err(ReleaseError::Invalid(format!(
                "provider Release asset {} does not match the expected digest and size",
                file.filename,
            )));
        }
    }
    Ok(())
}

fn read_published_release(
    release_json_path: &Path,
    tag: &str,
) -> Result<ProviderRelease, ReleaseError> {
    let provider: ProviderRelease = serde_json::from_slice(&fs::read(release_json_path)?)?;
    if provider.id == 0 || provider.tag_name != tag || provider.draft || provider.prerelease {
        return Err(ReleaseError::Invalid(
            "existing provider Release identity is not the requested published Release".into(),
        ));
    }
    Ok(provider)
}

fn verify_exact_distribution(
    manifest: &ReleaseManifest,
    dist: &Path,
    release_json_path: &Path,
    tag_commit: &str,
) -> Result<(u64, BTreeMap<String, crate::manifest::FileRecord>), ReleaseError> {
    let validated = manifest.validate_staged(dist)?;
    if manifest.commit != tag_commit {
        return Err(ReleaseError::Invalid(
            "candidate commit does not match the immutable provider tag".into(),
        ));
    }
    let provider = read_published_release(release_json_path, &manifest.tag)?;

    let mut expected = validated.files;
    let sums_path = dist.join("SHA256SUMS");
    let sums = fs::read(&sums_path)?;
    expected.insert(
        "SHA256SUMS".into(),
        crate::manifest::FileRecord {
            filename: "SHA256SUMS".into(),
            bytes: sums.len() as u64,
            sha256: crate::manifest::sha256_file(&sums_path)?,
        },
    );
    let mut observed = BTreeMap::new();
    for asset in provider.assets {
        let digest = asset.digest.ok_or_else(|| {
            ReleaseError::Invalid(format!(
                "provider Release asset {} has no digest",
                asset.name
            ))
        })?;
        let digest = digest.strip_prefix("sha256:").ok_or_else(|| {
            ReleaseError::Invalid(format!("unsupported provider digest for {}", asset.name))
        })?;
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ReleaseError::Invalid(format!(
                "provider Release asset {} has an invalid digest",
                asset.name
            )));
        }
        if observed
            .insert(
                asset.name.clone(),
                (digest.to_ascii_lowercase(), asset.size),
            )
            .is_some()
        {
            return Err(ReleaseError::Invalid(format!(
                "provider Release contains duplicate asset {}",
                asset.name
            )));
        }
    }
    if observed.len() != expected.len() {
        return Err(ReleaseError::Invalid(format!(
            "provider Release asset count mismatch (expected {}, observed {})",
            expected.len(),
            observed.len()
        )));
    }
    for (name, record) in &expected {
        let Some((digest, size)) = observed.get(name) else {
            return Err(ReleaseError::Invalid(format!(
                "provider Release is missing candidate asset {name}"
            )));
        };
        if digest != &record.sha256 || size != &record.bytes {
            return Err(ReleaseError::Invalid(format!(
                "provider Release asset {name} does not match the candidate digest or size"
            )));
        }
    }

    Ok((provider.id, expected))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;

    use super::*;
    use crate::manifest::{RELEASE_PLATFORMS, sha256_file, write_checksums};

    fn candidate() -> (
        tempfile::TempDir,
        ReleaseManifest,
        String,
        std::path::PathBuf,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let dist = temp.path().join("dist");
        fs::create_dir_all(dist.join("Formula")).unwrap();
        let commit = "a".repeat(40);
        for platform in RELEASE_PLATFORMS.iter() {
            let target = platform.target;
            let extension = platform.extension;
            fs::write(
                dist.join(format!("ai-cockpit-v0.2.90-{target}.{extension}")),
                format!("archive-{target}"),
            )
            .unwrap();
            fs::write(
                dist.join(format!("ai-cockpit-v0.2.90-{target}.spdx.json")),
                format!("sbom-{target}"),
            )
            .unwrap();
        }
        fs::write(dist.join("Formula/ai-cockpit.rb"), "formula").unwrap();
        let manifest =
            ReleaseManifest::from_staged_dist("0.2.90", "v0.2.90", &commit, &"b".repeat(64), &dist)
                .unwrap();
        fs::write(
            dist.join("release-manifest.json"),
            manifest.canonical_bytes().unwrap(),
        )
        .unwrap();
        write_checksums(&manifest, &dist).unwrap();
        let validated = manifest.validate_staged(&dist).unwrap();
        let mut assets = BTreeMap::new();
        for (name, record) in validated.files {
            assets.insert(
                name,
                serde_json::json!({"digest": format!("sha256:{}", record.sha256), "size": record.bytes}),
            );
        }
        let sums = dist.join("SHA256SUMS");
        assets.insert(
            "SHA256SUMS".into(),
            serde_json::json!({"digest": format!("sha256:{}", sha256_file(&sums).unwrap()), "size": fs::metadata(&sums).unwrap().len()}),
        );
        let release_json = temp.path().join("release.json");
        let api_assets = assets
            .into_iter()
            .map(|(name, value)| {
                serde_json::json!({
                    "name": name,
                    "digest": value["digest"],
                    "size": value["size"]
                })
            })
            .collect::<Vec<_>>();
        fs::write(
            &release_json,
            serde_json::to_vec(&serde_json::json!({
                "id": 91,
                "tag_name": "v0.2.90",
                "draft": false,
                "prerelease": false,
                "assets": api_assets
            }))
            .unwrap(),
        )
        .unwrap();
        (temp, manifest, commit, release_json)
    }

    #[test]
    fn provider_receipt_reuses_only_an_exact_existing_release() {
        let (temp, manifest, commit, release_json) = candidate();
        let receipt = verify_existing_release(
            &temp.path().join("dist/release-manifest.json"),
            &temp.path().join("dist"),
            &release_json,
            &commit,
        )
        .unwrap();
        assert_eq!(receipt.state, "reused");
        assert_eq!(receipt.provider_release_id, 91);
        assert_eq!(receipt.tag, manifest.tag);
        assert_eq!(receipt.asset_count, 13);
    }

    #[test]
    fn provider_receipt_rejects_a_different_intel_archive_digest() {
        let (temp, _manifest, commit, release_json) = candidate();
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&release_json).unwrap()).unwrap();
        let intel = value["assets"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|asset| asset["name"] == "ai-cockpit-v0.2.90-x86_64-apple-darwin.tar.gz")
            .expect("Intel archive in staged release fixture");
        intel["digest"] = serde_json::Value::String(format!("sha256:{}", "c".repeat(64)));
        fs::write(&release_json, serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(
            verify_existing_release(
                &temp.path().join("dist/release-manifest.json"),
                &temp.path().join("dist"),
                &release_json,
                &commit,
            )
            .is_err()
        );
    }
}
