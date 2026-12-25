use super::{
    DispatchTarget, GitCommit, PullRequest, git_output, github_json, object_id,
    observe_bound_source, verify_dispatch_target, verify_origin, verify_source_checkout,
};
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_protocol::source_release::{ReleaseBranchBinding, SourceReleaseEvidence};
use std::{num::NonZeroU64, path::Path};

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

fn remote_tip(root: &Path, branch: &str) -> Result<String> {
    let reference = format!("refs/heads/{branch}");
    let output = git_output(root, &["ls-remote", "--heads", "origin", &reference])?;
    exact_remote_tip(&output, &reference)
}

fn exact_remote_tip(output: &[u8], reference: &str) -> Result<String> {
    let raw = std::str::from_utf8(output)?;
    let mut lines = raw.lines();
    let (revision, observed) = lines
        .next()
        .and_then(|line| line.split_once('\t'))
        .context("missing release branch ref")?;
    ensure!(
        observed == reference && lines.next().is_none(),
        "release branch ref observation is ambiguous"
    );
    Ok(object_id(revision)?.to_owned())
}

fn source_tree(root: &Path, revision: &str) -> Result<String> {
    let spec = format!("{revision}^{{tree}}");
    let raw = String::from_utf8(git_output(root, &["rev-parse", "--verify", &spec])?)?;
    Ok(object_id(raw.trim_end())?.to_owned())
}

fn verify_lineage(root: &Path, anchor: &str, candidate: &str) -> Result<()> {
    object_id(anchor)?;
    object_id(candidate)?;
    git_output(root, &["merge-base", "--is-ancestor", anchor, candidate])
        .context("release candidate must descend from the accepted main anchor")?;
    let range = format!("{anchor}..{candidate}");
    ensure!(
        git_output(root, &["rev-list", "--merges", &range])?.is_empty(),
        "release branch may not introduce unreviewed merge ancestry"
    );
    Ok(())
}

pub(super) fn observe(
    root: &Path,
    repository: &str,
    candidate: &str,
    tag: &str,
    pull_request: NonZeroU64,
    ci_run: NonZeroU64,
) -> Result<SourceReleaseEvidence> {
    verify_origin(root, repository)?;
    object_id(candidate)?;
    ensure!(
        super::super::canonical_tag(tag),
        "release branch needs a canonical planned version"
    );
    let branch = format!("release/{tag}");
    let candidate_tree = verify_source_checkout(root, candidate)?;
    ensure!(
        git_output(root, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty(),
        "release branch source must be clean"
    );
    let endpoint = format!("repos/{repository}");
    let pull: PullRequest = github_json(root, &format!("{endpoint}/pulls/{pull_request}"))?;
    let anchor = object_id(&pull.merge_commit_sha)?.to_owned();
    verify_lineage(root, &anchor, candidate)?;
    let anchor_tree = source_tree(root, &anchor)?;
    let mut evidence =
        observe_bound_source(root, repository, &anchor, anchor_tree, pull_request, ci_run)?;
    ensure!(
        evidence.target.source_revision == anchor,
        "release anchor changed during verification"
    );
    let current_main = remote_tip(root, &evidence.target.default_branch)?;
    git_output(
        root,
        &["merge-base", "--is-ancestor", &anchor, &current_main],
    )
    .context("accepted release anchor must remain in the default branch lineage")?;
    ensure!(
        remote_tip(root, &branch)? == candidate,
        "current release branch tip differs from the candidate"
    );
    let observed: GitCommit = github_json(root, &format!("{endpoint}/git/commits/{candidate}"))?;
    ensure!(
        observed.sha == candidate && observed.tree.sha == candidate_tree,
        "provider release candidate tree differs from the checkout"
    );
    verify_dispatch_target(
        root,
        repository,
        DispatchTarget {
            repository_id: evidence.target.repository_id,
            expected_branch: &branch,
            dispatched_head: candidate,
        },
    )?;
    let workflow_revision = std::env::var("GITHUB_WORKFLOW_SHA")?;
    ensure!(
        workflow_revision == candidate,
        "release workflow revision differs from its branch candidate"
    );
    let manifest = root.join(MANIFEST);
    ensure!(
        std::fs::symlink_metadata(&manifest)?.is_file(),
        "release manifest must be a regular file"
    );
    let manifest_bytes = std::fs::read(manifest)?;
    let object = format!("{candidate}:{MANIFEST}");
    ensure!(
        git_output(root, &["show", &object])? == manifest_bytes,
        "release manifest differs from the committed candidate"
    );
    ensure!(
        remote_tip(root, &branch)? == candidate,
        "release branch moved during evidence binding"
    );
    evidence.branch_binding = Some(ReleaseBranchBinding {
        branch,
        candidate_revision: candidate.into(),
        candidate_tree,
        workflow_revision,
        manifest_digest: Digest::sha256_bytes(&manifest_bytes),
        run_id: std::env::var("GITHUB_RUN_ID")?.parse()?,
        run_attempt: std::env::var("GITHUB_RUN_ATTEMPT")?.parse()?,
        actor: std::env::var("GITHUB_ACTOR")?,
    });
    Ok(evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_branch_lineage_rejects_unrelated_and_merged_candidates() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let git = |args: &[&str]| {
            String::from_utf8(git_output(root, args).unwrap())
                .unwrap()
                .trim_end()
                .to_owned()
        };
        git(&["init", "-q"]);
        git(&["config", "user.name", "Release lineage fixture"]);
        git(&["config", "user.email", "release-fixture@example.invalid"]);
        git(&["commit", "--allow-empty", "-qm", "anchor"]);
        let anchor = git(&["rev-parse", "HEAD"]);
        let tree = git(&["rev-parse", "HEAD^{tree}"]);
        let linear = git(&["commit-tree", &tree, "-p", &anchor, "-m", "linear"]);
        let unrelated = git(&["commit-tree", &tree, "-m", "unrelated"]);
        let merged = git(&[
            "commit-tree",
            &tree,
            "-p",
            &linear,
            "-p",
            &unrelated,
            "-m",
            "merge",
        ]);
        assert!(verify_lineage(root, &anchor, &anchor).is_ok());
        assert!(verify_lineage(root, &anchor, &linear).is_ok());
        assert!(verify_lineage(root, &anchor, &unrelated).is_err());
        assert!(verify_lineage(root, &anchor, &merged).is_err());
    }

    #[test]
    fn release_branch_ref_must_be_unique_and_exact() {
        let sha = "a".repeat(40);
        let reference = "refs/heads/release/v2.0.1";
        let valid = format!("{sha}\t{reference}\n");
        assert_eq!(exact_remote_tip(valid.as_bytes(), reference).unwrap(), sha);
        for invalid in [
            String::new(),
            format!("{sha}\trefs/heads/main\n"),
            format!("{valid}{valid}"),
            format!("bad\t{reference}\n"),
        ] {
            assert!(exact_remote_tip(invalid.as_bytes(), reference).is_err());
        }
    }
}
