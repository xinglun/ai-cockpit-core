use anyhow::{Context, Result, anyhow, ensure};
use cockpit_cli::release_observation::ReleaseObservation;
use cockpit_release::{
    archive::{ArchiveKind, ArchiveTarget},
    manifest::{ReleaseManifest, sha256_file},
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn run(dist: PathBuf) -> std::result::Result<(), Box<dyn std::error::Error>> {
    execute(&dist).map_err(Into::into)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BuildSource {
    revision: String,
    tree: String,
}

impl BuildSource {
    fn from_environment() -> Result<Self> {
        let source = Self {
            revision: env::var("VERIFIED_RELEASE_SOURCE_REVISION")?,
            tree: env::var("VERIFIED_RELEASE_SOURCE_TREE")?,
        };
        ensure!(
            full_commit(&source.revision) && full_commit(&source.tree),
            "verified release source must include a full commit and tree"
        );
        Ok(source)
    }

    fn verify_identity(&self, observed: &Self) -> Result<()> {
        ensure!(
            self == observed,
            "checkout commit or tree differs from verified release source"
        );
        Ok(())
    }

    fn verify_checkout(&self, observation: &ReleaseObservation) -> Result<()> {
        self.verify_identity(&Self {
            revision: git(
                observation,
                &[
                    "--no-replace-objects",
                    "rev-parse",
                    "--verify",
                    "HEAD^{commit}",
                ],
            )?,
            tree: git(
                observation,
                &[
                    "--no-replace-objects",
                    "rev-parse",
                    "--verify",
                    "HEAD^{tree}",
                ],
            )?,
        })?;
        git(
            observation,
            &["--no-replace-objects", "diff", "--quiet", "HEAD", "--"],
        )
        .context("verified release source has tracked changes")?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BuildSourceReceipt {
    source: BuildSource,
    target: String,
    archive_sha256: String,
    sbom_sha256: String,
}

impl BuildSourceReceipt {
    fn path(dist: &Path, target: ArchiveTarget) -> PathBuf {
        dist.join(format!("build-source-{}.json", target.rust_target))
    }

    fn read(dist: &Path, target: ArchiveTarget) -> Result<Self> {
        let path = Self::path(dist, target);
        let file = fs::File::open(&path).with_context(|| {
            format!("missing platform source receipt for {}", target.rust_target)
        })?;
        let mut bytes = Vec::new();
        file.take(8193).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 8192, "oversized platform source receipt");
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn verify(&self, source: &BuildSource, target: &str, archive: &str, sbom: &str) -> Result<()> {
        source.verify_identity(&self.source)?;
        ensure!(
            self.target == target,
            "platform source receipt identifies a different target"
        );
        ensure!(
            self.archive_sha256 == archive && self.sbom_sha256 == sbom,
            "platform archive or SBOM does not match its source receipt"
        );
        Ok(())
    }
}

pub(crate) fn verify_build_source(
    target: Option<&str>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut observation = ReleaseObservation::new();
    let source = BuildSource::from_environment()?;
    source.verify_checkout(&observation)?;
    if let Some(target) = target {
        let target = ArchiveTarget::from_rust_target(target)?;
        let dist = Path::new("dist");
        let version = crate::build_artifacts::workspace_version_with_observation(&mut observation)?;
        let stem = format!("ai-cockpit-v{version}-{}", target.rust_target);
        let extension = match target.kind {
            ArchiveKind::TarGz => "tar.gz",
            ArchiveKind::Zip => "zip",
        };
        let receipt = BuildSourceReceipt {
            source,
            target: target.rust_target.into(),
            archive_sha256: sha256_file(&dist.join(format!("{stem}.{extension}")))?,
            sbom_sha256: sha256_file(&dist.join(format!("{stem}.spdx.json")))?,
        };
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(BuildSourceReceipt::path(dist, target))?
            .write_all(&serde_json::to_vec(&receipt)?)?;
    }
    Ok(())
}

fn execute(dist: &Path) -> Result<()> {
    let mut observation = ReleaseObservation::new();
    let workflow_head = env::var("HEAD_REVISION")?;
    ensure!(
        full_commit(&workflow_head),
        "typed ReleasePlan workflow head must be a full immutable commit SHA"
    );
    let github_sha = env::var("GITHUB_SHA")?;
    ensure!(
        workflow_head == github_sha,
        "typed ReleasePlan workflow head does not match the workflow execution revision"
    );
    let version = crate::build_artifacts::workspace_version_with_observation(&mut observation)
        .map_err(|error| anyhow!("{error}"))?;
    let tag = format!("v{version}");
    if env::var("GITHUB_REF")?.starts_with("refs/tags/") {
        let reference = env::var("GITHUB_REF_NAME")?;
        ensure!(
            reference == tag,
            "tag {reference} does not match workspace version {version}"
        );
    }
    let mode = env::var("PLAN_MODE")?;
    let commit = source_commit(
        SourceRoute {
            mode: &mode,
            independent: env::var("INPUT_SOURCE_ONLY_RELEASE_BRANCH").as_deref() == Ok("true"),
            reference: &env::var("GITHUB_REF")?,
        },
        &github_sha,
        &tag,
        &env::var("INPUT_TO_TAG").unwrap_or_default(),
        &env::var("RELEASE_SOURCE_REVISION").unwrap_or_default(),
        |tag| {
            let reference = format!("refs/tags/{tag}");
            let peeled = format!("{reference}^{{}}");
            let text = git(&observation, &["ls-remote", "origin", &reference, &peeled])?;
            annotated_tag(&text, &reference)
        },
        |sha| {
            git(
                &observation,
                &["rev-parse", "--verify", &format!("{sha}^{{commit}}")],
            )
        },
    )?;
    let source = BuildSource::from_environment()?;
    ensure!(
        commit == source.revision,
        "release tag or workflow commit differs from verified release source"
    );
    source.verify_checkout(&observation)?;
    let lock_sha = sha256_file(Path::new("Cargo.lock"))?;
    let manifest = ReleaseManifest::from_staged_dist(&version, &tag, &commit, &lock_sha, dist)?;
    for artifact in manifest.artifacts() {
        let target = ArchiveTarget::from_rust_target(&artifact.target)?;
        BuildSourceReceipt::read(dist, target)?.verify(
            &source,
            &artifact.target,
            &artifact.archive.sha256,
            &artifact.sbom.sha256,
        )?;
    }
    crate::write_candidate_manifest(dist, manifest, None).map_err(|error| anyhow!("{error}"))
}

struct SourceRoute<'a> {
    mode: &'a str,
    independent: bool,
    reference: &'a str,
}

fn source_commit(
    route: SourceRoute<'_>,
    github_sha: &str,
    tag: &str,
    input_tag: &str,
    release_source: &str,
    resolve_tag: impl FnOnce(&str) -> Result<Option<String>>,
    resolve_commit: impl FnOnce(&str) -> Result<String>,
) -> Result<String> {
    let SourceRoute {
        mode,
        independent,
        reference,
    } = route;
    if independent {
        ensure!(
            mode == "source_only_release"
                && input_tag == tag
                && reference == format!("refs/heads/release/{tag}")
                && full_commit(release_source)
                && release_source == github_sha,
            "pending immutable tag requires the exact independent Release source"
        );
        if let Some(observed) = resolve_tag(tag)? {
            ensure!(
                observed == release_source,
                "immutable tag does not match typed ReleasePlan source"
            );
        }
        let observed = resolve_commit(release_source)?;
        ensure!(
            observed == release_source,
            "independent Release source is not the workflow commit"
        );
        return Ok(observed);
    }
    match mode {
        "historical_tag_recovery" | "normal_release" | "source_only_release" => {
            ensure!(
                input_tag == tag,
                "requested release tag does not match workspace version"
            );
            if matches!(mode, "normal_release" | "source_only_release") {
                ensure!(
                    full_commit(release_source),
                    "typed ReleasePlan source must be a full immutable commit SHA"
                );
            }
            let observed = resolve_tag(tag)?.context("public immutable tag is missing")?;
            if matches!(mode, "normal_release" | "source_only_release") {
                ensure!(
                    observed == release_source,
                    "immutable tag does not match typed ReleasePlan source"
                );
            }
            Ok(observed)
        }
        _ => {
            let commit = resolve_commit(github_sha)?;
            ensure!(
                commit == github_sha,
                "workflow checkout does not resolve GitHub SHA"
            );
            Ok(commit)
        }
    }
}

fn annotated_tag(text: &str, reference: &str) -> Result<Option<String>> {
    cockpit_release::remote_tag::annotated_commit(text, reference).map_err(anyhow::Error::msg)
}

fn full_commit(revision: &str) -> bool {
    cockpit_core::lower_hex::has_width(revision, &[40])
}

fn git(observation: &ReleaseObservation, args: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    command.args(args);
    let output = observation.output(command)?;
    ensure!(
        output.status.success(),
        "Git release fact query failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregate_git_observation_deadline_refuses_actual_git_probe() {
        assert!(
            git(&ReleaseObservation::new(), &["--version"])
                .unwrap()
                .starts_with("git version")
        );
        cockpit_git::with_observation_deadline(std::time::Instant::now(), || {
            assert!(git(&ReleaseObservation::new(), &["--version"]).is_err());
        });
    }

    #[test]
    fn platform_receipt_rejects_wrong_source_target_or_artifact() {
        let source = BuildSource {
            revision: "a".repeat(40),
            tree: "b".repeat(40),
        };
        let expected_target = "x86_64-apple-darwin";
        let archive = "c".repeat(64);
        let sbom = "d".repeat(64);
        let receipt = BuildSourceReceipt {
            source: source.clone(),
            target: expected_target.into(),
            archive_sha256: archive.clone(),
            sbom_sha256: sbom.clone(),
        };
        assert!(
            receipt
                .verify(&source, expected_target, &archive, &sbom)
                .is_ok()
        );
        assert!(
            receipt
                .verify(&source, "x86_64-unknown-linux-gnu", &archive, &sbom)
                .is_err()
        );
        assert!(
            receipt
                .verify(&source, expected_target, &sbom, &sbom)
                .is_err()
        );
        assert!(
            receipt
                .verify(&source, expected_target, &archive, &archive)
                .is_err()
        );
        let wrong_tree = BuildSource {
            revision: source.revision.clone(),
            tree: "c".repeat(40),
        };
        let wrong_revision = BuildSource {
            revision: "d".repeat(40),
            tree: source.tree.clone(),
        };
        assert!(
            receipt
                .verify(&wrong_tree, expected_target, &archive, &sbom)
                .is_err()
        );
        assert!(
            receipt
                .verify(&wrong_revision, expected_target, &archive, &sbom)
                .is_err()
        );
        let directory = tempfile::tempdir().unwrap();
        let target = ArchiveTarget::from_rust_target(expected_target).unwrap();
        assert!(BuildSourceReceipt::read(directory.path(), target).is_err());
        fs::write(
            BuildSourceReceipt::path(directory.path(), target),
            serde_json::to_vec(&receipt).unwrap(),
        )
        .unwrap();
        assert_eq!(
            BuildSourceReceipt::read(directory.path(), target).unwrap(),
            receipt
        );
    }

    #[test]
    fn remote_tag_absence_is_distinct_from_lightweight_or_corrupt_records() {
        let reference = "refs/tags/v1.2.3";
        let object = "a".repeat(40);
        let commit = "b".repeat(40);
        let direct = format!("{object}\t{reference}\n");
        let peeled = format!("{commit}\t{reference}^{{}}\n");
        assert_eq!(annotated_tag("", reference).unwrap(), None);
        assert_eq!(
            annotated_tag(&format!("{direct}{peeled}"), reference).unwrap(),
            Some(commit)
        );
        for wrong in [
            direct.clone(),
            peeled.clone(),
            format!("{direct}{direct}{peeled}"),
            "malformed".to_owned(),
        ] {
            assert!(annotated_tag(&wrong, reference).is_err());
        }
    }

    #[test]
    fn pending_tag_requires_explicit_bound_release_branch() {
        let sha = "a".repeat(40);
        let branch = "refs/heads/release/v1.2.3";
        let select =
            |mode: &str, independent: bool, reference: &str, source: &str, tag: Option<String>| {
                source_commit(
                    SourceRoute {
                        mode,
                        independent,
                        reference,
                    },
                    &sha,
                    "v1.2.3",
                    "v1.2.3",
                    source,
                    |_| Ok(tag),
                    |revision| Ok(revision.to_owned()),
                )
            };
        assert_eq!(
            select("source_only_release", true, branch, &sha, None).unwrap(),
            sha
        );
        assert_eq!(
            select("source_only_release", true, branch, &sha, Some(sha.clone())).unwrap(),
            sha
        );
        assert!(select("source_only_release", false, branch, &sha, None).is_err());
        assert!(select("normal_release", true, branch, &sha, None).is_err());
        assert!(select("source_only_preview", true, branch, &sha, None).is_err());
        assert!(select("source_only_release", true, "refs/heads/main", &sha, None).is_err());
        assert!(select("source_only_release", true, branch, &"b".repeat(40), None).is_err());
        assert!(
            select(
                "source_only_release",
                true,
                branch,
                &sha,
                Some("b".repeat(40))
            )
            .is_err()
        );
    }

    #[test]
    fn selects_the_bound_historical_normal_and_workflow_sources() {
        let head = "a".repeat(40);
        let source = "b".repeat(40);
        for (mode, expected) in [
            ("historical_tag_recovery", &source),
            ("normal_release", &source),
            ("source_only_release", &source),
            ("workflow_snapshot", &head),
        ] {
            let result = source_commit(
                SourceRoute {
                    mode,
                    independent: false,
                    reference: "refs/heads/main",
                },
                &head,
                "v1.2.3",
                "v1.2.3",
                &source,
                |tag| {
                    assert_eq!(tag, "v1.2.3");
                    Ok(Some(source.clone()))
                },
                |revision| {
                    assert_eq!(revision, head);
                    Ok(head.clone())
                },
            )
            .unwrap();
            assert_eq!(&result, expected);
        }
        let mismatch = source_commit(
            SourceRoute {
                mode: "normal_release",
                independent: false,
                reference: "refs/heads/main",
            },
            &head,
            "v1.2.3",
            "v1.2.3",
            &source,
            |_| Ok(Some(head.clone())),
            |_| unreachable!(),
        )
        .unwrap_err();
        assert!(
            mismatch
                .to_string()
                .contains("does not match typed ReleasePlan source")
        );
    }
}
