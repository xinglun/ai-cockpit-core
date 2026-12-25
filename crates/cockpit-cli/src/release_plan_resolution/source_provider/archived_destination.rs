use super::{DispatchTarget, github_json, object_id, repository_path, verify_dispatch_target};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU64, path::Path};

#[derive(Deserialize)]
struct ProviderRepository {
    id: NonZeroU64,
    full_name: String,
    default_branch: String,
}

#[derive(Deserialize)]
struct ProviderBranch {
    name: String,
    commit: ProviderCommit,
}

#[derive(Deserialize)]
struct ProviderCommit {
    sha: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CurrentArchivedDestination {
    repository_id: NonZeroU64,
    repository: String,
    default_branch: String,
    default_head: String,
    release_tag: String,
    local_tag: LocalTag,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum LocalTag {
    Absent,
    Commit { object: String, commit: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArchivedPlanBinding {
    work_item: String,
    finish: String,
    archive: String,
    destination: CurrentArchivedDestination,
}

impl ArchivedPlanBinding {
    fn matches(
        &self,
        tag: &str,
        head: &str,
        work_item: &str,
        current: &CurrentArchivedDestination,
    ) -> Result<()> {
        object_id(&self.finish)?;
        object_id(&self.archive)?;
        ensure!(
            self.work_item == work_item
                && self.archive == head
                && current.release_tag == tag
                && self.destination == *current
                && matches!(&current.local_tag, LocalTag::Commit { commit, .. } if commit == &self.finish),
            "archived plan source, current destination or the exact local tag object changed; do not produce a ReleasePlan"
        );
        Ok(())
    }
}

pub(crate) fn bound_archive_source(
    root: &Path,
    encoded: &str,
    tag: &str,
    head: &str,
    work_item: &str,
) -> Result<String> {
    ensure!(
        encoded.len() <= 16 * 1024,
        "archived destination binding too large"
    );
    let binding: ArchivedPlanBinding = serde_json::from_str(encoded)?;
    let repository = std::env::var("GITHUB_REPOSITORY")
        .context("authenticated deployment dispatch has no repository identity")?;
    let current = observe_current_archived_destination(root, &repository, tag)?;
    binding.matches(tag, head, work_item, &current)?;
    let contract_path = format!(".ai/work-items/archive/{work_item}.contract.json");
    let committed = local_git(root, &["show", &format!("{head}:{contract_path}")])?;
    ensure!(
        committed.len() <= 1024 * 1024,
        "archived Contract exceeds verification budget"
    );
    let contract: serde_json::Value = serde_json::from_str(&committed)?;
    let prefix = format!("https://github.com/{}/pull/", current.repository);
    let number = contract["resourceContext"]["pullRequest"]
        .as_str()
        .and_then(|url| url.strip_prefix(&prefix))
        .and_then(|id| {
            id.parse::<NonZeroU64>()
                .ok()
                .filter(|number| number.to_string() == id)
        })
        .context("archived Contract does not identify the exact historical PR")?;
    let pr: serde_json::Value = github_json(
        root,
        &format!("repos/{}/pulls/{number}", current.repository),
    )?;
    let repository_id = current.repository_id.get();
    ensure!(
        pr["base"]["repo"]["id"].as_u64() == Some(repository_id)
            && pr["head"]["repo"]["id"].as_u64() == Some(repository_id),
        "historical PR does not belong to the independently verified deployment repository"
    );
    let bytes = serde_json::to_vec(&pr)?;
    cockpit_git::with_read_only_observation(|| {
        cockpit_repository::validate_release_archive_transition(
            root,
            work_item,
            &binding.finish,
            head,
            Some(cockpit_repository::ReleaseArchiveProviderEvidence {
                repository: &current.repository,
                pull_request_json: &bytes,
                default_head: &current.default_head,
            }),
        )
    })?;
    ensure!(
        observe_current_archived_destination(root, &repository, tag)? == current,
        "current release target changed during historical provider validation"
    );
    Ok(binding.finish)
}

fn local_git(root: &Path, args: &[&str]) -> Result<String> {
    let output = cockpit_git::with_read_only_observation(|| {
        let mut command = cockpit_git::observation_command();
        command
            .current_dir(root)
            .arg("--no-replace-objects")
            .args(args);
        cockpit_cli::release_observation::ReleaseObservation::new().output(command)
    })
    .context("read exact local Git evidence for archived deployment")?;
    ensure!(
        output.status.success() && output.stderr.is_empty(),
        "local deployment references are unknown; preserve the archive and use an existing authorized successor through work-item recover if appropriate"
    );
    Ok(String::from_utf8(output.stdout)?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

fn branch_segment(branch: &str) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::new();
    for byte in branch.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn local_release_tag(root: &Path, tag: &str) -> Result<LocalTag> {
    let reference = format!("refs/tags/{tag}");
    let listing = local_git(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(objectname)",
            &reference,
        ],
    )?;
    let mut object = None;
    for line in listing.lines() {
        let (name, found) = line
            .split_once('\t')
            .context("local tag listing malformed")?;
        if name == reference {
            ensure!(
                object.replace(object_id(found)?.to_owned()).is_none(),
                "local tag is ambiguous"
            );
        }
    }
    let Some(object) = object else {
        return Ok(LocalTag::Absent);
    };
    ensure!(
        local_git(root, &["cat-file", "-t", &object])? == "tag",
        "historical release requires an annotated local tag object"
    );
    let commit = local_git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{object}^{{commit}}"),
        ],
    )
    .context(
        "an existing local release tag must peel to a readable commit, not be treated as absent",
    )?;
    object_id(&commit)?;
    ensure!(
        local_git(
            root,
            &["rev-parse", "--verify", "--end-of-options", &reference]
        )? == object,
        "local release tag changed while it was being observed"
    );
    Ok(LocalTag::Commit { object, commit })
}

fn exact_local_target(
    root: &Path,
    repository: &str,
    default_branch: &str,
    default_head: &str,
) -> Result<()> {
    let configured = local_git(root, &["remote", "get-url", "--all", "origin"])?;
    let url = format!("https://github.com/{repository}");
    ensure!(
        configured == url || configured == format!("{url}.git"),
        "local checkout remote does not match the independently verified deployment repository"
    );
    let tracking = format!("refs/remotes/origin/{default_branch}");
    ensure!(
        local_git(
            root,
            &["rev-parse", "--verify", "--end-of-options", &tracking]
        )? == default_head
            && local_git(root, &["cat-file", "-t", default_head])? == "commit",
        "local tracking ref does not match the independently observed provider default commit; no implicit fetch was attempted"
    );
    Ok(())
}

pub(crate) fn observe_current_archived_destination(
    root: &Path,
    repository: &str,
    tag: &str,
) -> Result<CurrentArchivedDestination> {
    cockpit_cli::release_observation::ReleaseObservation::new()
        .within(|| observe_archived_destination(root, repository, tag))
}

fn observe_archived_destination(
    root: &Path,
    repository: &str,
    tag: &str,
) -> Result<CurrentArchivedDestination> {
    let repository = repository_path(repository)?;
    ensure!(
        super::super::canonical_tag(tag),
        "an exact authorized archived release tag is required"
    );
    let endpoint = format!("repos/{repository}");
    let remote: ProviderRepository = github_json(root, &endpoint)?;
    ensure!(
        remote.full_name == repository && !remote.default_branch.is_empty(),
        "provider did not identify the current deployment repository and default branch"
    );
    local_git(
        root,
        &[
            "check-ref-format",
            &format!("refs/heads/{}", remote.default_branch),
        ],
    )?;
    let branch_endpoint_name = branch_segment(&remote.default_branch);
    let branch: ProviderBranch =
        github_json(root, &format!("{endpoint}/branches/{branch_endpoint_name}"))?;
    ensure!(
        branch.name == remote.default_branch,
        "provider did not return its independently identified default branch"
    );
    object_id(&branch.commit.sha)?;
    let dispatch_head = std::env::var("GITHUB_SHA")
        .context("authenticated deployment dispatch has no Git source identity")?;
    object_id(&dispatch_head)?;
    ensure!(
        local_git(root, &["rev-parse", "--verify", "--end-of-options", "HEAD"])? == dispatch_head,
        "local checkout does not identify the authenticated current workflow revision"
    );
    verify_dispatch_target(
        root,
        repository,
        DispatchTarget {
            repository_id: remote.id,
            expected_branch: &remote.default_branch,
            dispatched_head: &dispatch_head,
        },
    )?;
    exact_local_target(root, repository, &remote.default_branch, &branch.commit.sha)?;
    let local_tag = local_release_tag(root, tag)?;
    Ok(CurrentArchivedDestination {
        repository_id: remote.id,
        repository: repository.to_owned(),
        default_branch: remote.default_branch,
        default_head: branch.commit.sha,
        release_tag: tag.to_owned(),
        local_tag,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ArchivedPlanBinding, CurrentArchivedDestination, LocalTag, exact_local_target,
        local_release_tag,
    };
    use std::{path::Path, process::Command};

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn plan_requires_exact_provider_source_ref_and_annotated_tag_object() {
        let finish = "a".repeat(40);
        let archive = "b".repeat(40);
        let make = |head: char, tag_object: char| CurrentArchivedDestination {
            repository_id: 23.try_into().unwrap(),
            repository: "example/project".into(),
            default_branch: "release/current".into(),
            default_head: head.to_string().repeat(40),
            release_tag: "v1.1.3".into(),
            local_tag: LocalTag::Commit {
                object: tag_object.to_string().repeat(40),
                commit: finish.clone(),
            },
        };
        let binding = ArchivedPlanBinding {
            work_item: "WI-FIXTURE".into(),
            finish: finish.clone(),
            archive: archive.clone(),
            destination: make('c', 'd'),
        };
        let matches =
            |current, archive: &str| binding.matches("v1.1.3", archive, "WI-FIXTURE", &current);
        assert!(matches(make('c', 'd'), &archive).is_ok());
        assert!(matches(make('e', 'd'), &archive).is_err());
        assert!(matches(make('c', 'e'), &archive).is_err());
        assert!(matches(make('c', 'd'), &"e".repeat(40)).is_err());
        let mut renamed = make('c', 'd');
        renamed.default_branch = "release/corrected".into();
        assert!(matches(renamed, &archive).is_err());
    }

    #[test]
    fn local_provider_default_ref_and_archived_tag_identify_distinct_objects() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        git(root, &["init", "-q"]);
        git(root, &["commit", "-qm", "archived source", "--allow-empty"]);
        let source = git(root, &["rev-parse", "HEAD"]);
        git(
            root,
            &["commit", "-qm", "deployment default", "--allow-empty"],
        );
        let default = git(root, &["rev-parse", "HEAD"]);
        git(
            root,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/fixture/project.git",
            ],
        );
        git(
            root,
            &["update-ref", "refs/remotes/origin/release/current", &source],
        );
        assert!(exact_local_target(root, "fixture/project", "release/current", &default).is_err());
        git(
            root,
            &[
                "update-ref",
                "refs/remotes/origin/release/current",
                &default,
                &source,
            ],
        );
        exact_local_target(root, "fixture/project", "release/current", &default).unwrap();
        assert!(exact_local_target(root, "foreign/project", "release/current", &default).is_err());
        assert!(matches!(
            local_release_tag(root, "v1.0.0").unwrap(),
            LocalTag::Absent
        ));
        cockpit_git::with_observation_deadline(std::time::Instant::now(), || {
            assert!(local_release_tag(root, "v1.0.0").is_err());
        });
        git(root, &["tag", "-a", "v1.0.0", &source, "-m", "archive"]);
        assert!(matches!(local_release_tag(root, "v1.0.0").unwrap(),
            LocalTag::Commit { object, commit } if commit == source && object != source));
        let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
        git(root, &["tag", "-a", "v1.0.1", &tree, "-m", "not a commit"]);
        assert!(local_release_tag(root, "v1.0.1").is_err());
        assert!(!root.join(".git/FETCH_HEAD").exists() && !root.join("target").exists());
    }
}
