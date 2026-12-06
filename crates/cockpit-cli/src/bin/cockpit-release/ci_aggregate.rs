use anyhow::{Context, Result, anyhow, ensure};
use cockpit_release::manifest::sha256_file;
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn run(dist: PathBuf) -> std::result::Result<(), Box<dyn std::error::Error>> {
    execute(&dist).map_err(Into::into)
}

fn execute(dist: &Path) -> Result<()> {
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
    let version =
        crate::build_artifacts::workspace_version().map_err(|error| anyhow!("{error}"))?;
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
        &mode,
        &github_sha,
        &tag,
        &env::var("INPUT_TO_TAG").unwrap_or_default(),
        &env::var("RELEASE_SOURCE_REVISION").unwrap_or_default(),
        |tag| {
            let reference = format!("refs/tags/{tag}^{{}}");
            let text = git(&["ls-remote", "origin", &reference])?;
            let (commit, actual) = text
                .split_once('\t')
                .context("public immutable tag is missing")?;
            ensure!(
                full_commit(commit) && actual == reference,
                "public tag does not resolve to one immutable commit"
            );
            Ok(commit.to_owned())
        },
        |sha| git(&["rev-parse", "--verify", &format!("{sha}^{{commit}}")]),
    )?;
    let lock_sha = sha256_file(Path::new("Cargo.lock"))?;
    crate::aggregate_candidate(dist, &version, &tag, &commit, &lock_sha, None)
        .map_err(|error| anyhow!("{error}"))
}

fn source_commit(
    mode: &str,
    github_sha: &str,
    tag: &str,
    input_tag: &str,
    release_source: &str,
    resolve_tag: impl FnOnce(&str) -> Result<String>,
    resolve_commit: impl FnOnce(&str) -> Result<String>,
) -> Result<String> {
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
            let observed = resolve_tag(tag)?;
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

fn full_commit(revision: &str) -> bool {
    revision.len() == 40
        && revision
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git").args(args).output()?;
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
                mode,
                &head,
                "v1.2.3",
                "v1.2.3",
                &source,
                |tag| {
                    assert_eq!(tag, "v1.2.3");
                    Ok(source.clone())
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
            "normal_release",
            &head,
            "v1.2.3",
            "v1.2.3",
            &source,
            |_| Ok(head.clone()),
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
